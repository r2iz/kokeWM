// SPDX-License-Identifier: GPL-3.0-or-later
//! The edges F1 keeps the shell's clients bound across (m6-plan F1, 6.1, 7.1's s11-edges):
//! each [`Edge`], where it runs ([`Place`]: an e2e session, or the TTY's GPU tests on the fake
//! KMS device and the fake session for what no nested or headless kokewm has), the order a run
//! may take them in, and [`EdgeRig`], which drives the e2e ones on a kokewm with the C# policy
//! host and, after each, expects the bound clients told what they were told before, their
//! census back and one GPU device. An [`EdgeScene`] adds a combination's own steps while each
//! edge holds and after it (`shell_glass`).
//!
//! On the e2e backends (nested, headless) the edges are: a session lock and its unlock; DPMS,
//! which these backends cannot do (`kokectl output power` is `unsupported`, an output-power
//! control's `set_mode` is told `failed` and is inert, and the other controls stay live:
//! 4.4a); an injected device loss (`--debug-allow-gpu-lost`, ADR-021); the policy host stopped
//! with SIGSTOP until kokewm cut it for its missed pings, killed it, and the Supervisor brought
//! a new one; and the host killed each time it starts until the Supervisor gives up (GiveUp:
//! kokeWM's own declarations, the groups staying).

use std::time::{Duration, Instant};

use koke_ipc::{ErrorCode, OutputSelector, Request, Response, Value};
use kokewm_core::testkit::client::{OutputPowerEvent, POWER_OFF, POWER_ON, TestClient};
use nix::unistd::Pid;
use rustix::process::Signal;

use crate::deadline::poll;
use crate::host_process::{HostKills, HostProcess, Stopped};
use crate::kokewm::Kokewm;
use crate::nested_policy::HELLO;
use crate::shell_bound::{SHELL_KINDS, ShellBound};
use crate::shell_ipc::{Ipc, Kind};

/// What kokewm logs when it starts the policy host (with its pid), when it cuts the host,
/// when it kills a service that did not take its SIGTERM, when a service exited, and when the
/// Supervisor gave up on the host.
const STARTED: &str = "started client";
const SERVICE: &str = "service=PolicyHost";
const CUT: &str = "cutting the policy host";
const KILLED: &str = "a service did not exit after SIGTERM; killing it";
const EXITED: &str = "service exited";
pub(crate) const GAVE_UP: &str = "kokeWM gave up on the policy host";
/// The log mark of a device rebuild, and of a loss (whoever injected it).
const RECOVERED: &str = "gpu recovered n=";
const LOST: &str = "gpu lost cause=";
/// How long a host may take to start and say hello, kokewm to cut a stopped one (three pings
/// a second apart) and kill it (5 s after its SIGTERM), and a rebuild to end.
const HOST_TIMEOUT: Duration = Duration::from_secs(30);
/// The least time between two losses: the debug guard gives up at the third within 2 s
/// ([`LossPacer`]).
const LOSS_SPACING: Duration = Duration::from_millis(1100);
/// The most hosts the GiveUp kills: the Supervisor gives up at the fifth failure within 20 s.
const MOST_KILLS: usize = 8;
const POLL: Duration = Duration::from_millis(20);

/// An edge of F1's.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Lock,
    VtRoundTrip,
    Dpms,
    Hotplug,
    DeviceLoss,
    PolicyHang,
    GiveUp,
}

/// Where an edge runs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    /// On a nested or headless kokewm ([`EdgeRig`]).
    E2e,
    /// Only on the TTY: the GPU tests' file of kokewm-core (the fake KMS device and session).
    TtyGpuTests(&'static str),
}

/// F1's rows of the TTY, by the TTY's combinations (m5a-plan F1): kokewm-core's GPU tests on
/// the fake KMS device and session.
const TTY_COMBINATIONS: &str = "crates/kokewm-core/src/app/tty/gpu_tests/combinations/shell.rs";

impl Edge {
    /// Every edge of F1's row.
    pub(crate) const ALL: [Self; 7] = [
        Self::Lock,
        Self::VtRoundTrip,
        Self::Dpms,
        Self::Hotplug,
        Self::DeviceLoss,
        Self::PolicyHang,
        Self::GiveUp,
    ];

    /// Where it runs: a VT round trip and an output's hot-plug only a TTY has.
    pub(crate) fn place(self) -> Place {
        match self {
            Self::VtRoundTrip | Self::Hotplug => Place::TtyGpuTests(TTY_COMBINATIONS),
            Self::Lock | Self::Dpms | Self::DeviceLoss | Self::PolicyHang | Self::GiveUp => {
                Place::E2e
            }
        }
    }

    /// The test of [`TTY_COMBINATIONS`] that takes it with the shell's clients bound, for an
    /// edge of the TTY's.
    pub(crate) fn tty_test(self) -> Option<&'static str> {
        match self {
            Self::VtRoundTrip => Some("the_shells_clients_stay_bound_across_a_vt_round_trip"),
            Self::Hotplug => Some("the_shells_clients_follow_an_outputs_hotplug"),
            Self::Dpms => Some("the_shells_clients_stay_bound_across_dpms"),
            Self::Lock | Self::DeviceLoss | Self::PolicyHang | Self::GiveUp => None,
        }
    }

    /// Whether it needs a policy host to act on.
    fn needs_a_host(self) -> bool {
        matches!(self, Self::PolicyHang | Self::GiveUp)
    }
}

/// Why a run cannot take its edges in that order.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum OrderError {
    /// The edge runs on the TTY only.
    NotInE2e(Edge),
    /// The edge needs a host, and the Supervisor gave up on it before.
    AfterGiveUp(Edge),
}

/// Whether an e2e run can take `edges` in that order: each runs in e2e, and none that needs a
/// host comes after a GiveUp (nothing brings a host back in a session).
pub(crate) fn check_order(edges: &[Edge]) -> Result<(), OrderError> {
    let mut given_up = false;
    for &edge in edges {
        if edge.place() != Place::E2e {
            return Err(OrderError::NotInE2e(edge));
        }
        if given_up && edge.needs_a_host() {
            return Err(OrderError::AfterGiveUp(edge));
        }
        given_up |= edge == Edge::GiveUp;
    }
    Ok(())
}

/// What a combination does around each edge of a run.
pub(crate) trait EdgeScene {
    /// While `edge` holds: the session locked, DPMS asked, the loss injected and not yet
    /// rebuilt, the host stopped, or the host given up (after kokewm gave up on it).
    fn during(&mut self, edge: Edge);

    /// Before the GiveUp's kills, with the current host stopped (I3-1): what the scene asks
    /// of the host then is answered by no host. The first disconnect ends it and the hosts
    /// after it are killed before they declare, so nothing is in flight at the GiveUp itself
    /// (a GiveUp with a notice in flight is the drive's L2). Nothing by default.
    fn before_give_up(&mut self) {}

    /// After `edge`, before the bound clients are expected told as before it.
    fn after(&mut self, edge: Edge);
}

/// The driver of the e2e edges on a kokewm started with `--debug-allow-gpu-lost` and the C#
/// policy host.
pub(crate) struct EdgeRig<'a> {
    kokewm: &'a Kokewm,
    ipc: &'a Ipc,
    locker: TestClient,
    powerless: TestClient,
    pacer: LossPacer,
}

impl<'a> EdgeRig<'a> {
    /// The rig of `kokewm`, asking over `ipc`; its lock client and its power client connect
    /// now.
    pub(crate) fn new(kokewm: &'a Kokewm, ipc: &'a Ipc) -> Self {
        let mut locker = kokewm.connect();
        let mut powerless = kokewm.connect();
        for client in [&mut locker, &mut powerless] {
            client.roundtrip_blocking().expect("a round trip");
        }
        Self {
            kokewm,
            ipc,
            locker,
            powerless,
            pacer: LossPacer::default(),
        }
    }

    /// Takes `edges` in order with `scene`; after each the clients of `bound` are told what
    /// they were told before the first, the census kinds of the shell ([`SHELL_KINDS`]) count
    /// what they counted, and kokewm holds one GPU device.
    ///
    /// # Panics
    /// If the order is not one an e2e run can take ([`check_order`]), or an edge or its check
    /// fails.
    pub(crate) fn run(
        &mut self,
        edges: &[Edge],
        bound: &mut ShellBound,
        scene: &mut dyn EdgeScene,
    ) {
        if let Err(e) = check_order(edges) {
            panic!("{edges:?}: {e:?}");
        }
        let before = bound
            .settle()
            .unwrap_or_else(|e| panic!("before the edges: the shell's clients are not bound: {e}"));
        let counts = shell_counts(self.ipc);
        for &edge in edges {
            self.take(edge, scene);
            scene.after(edge);
            bound.expect_told(&format!("after {edge:?}"), &before);
            expect_counts(self.ipc, &format!("after {edge:?}"), &counts);
            assert_eq!(
                self.ipc.kind("gpu.devices").count,
                1,
                "after {edge:?}: one GPU device"
            );
        }
    }

    fn take(&mut self, edge: Edge, scene: &mut dyn EdgeScene) {
        match edge {
            Edge::Lock => self.lock(scene),
            Edge::Dpms => self.dpms(scene),
            Edge::DeviceLoss => self.lose(scene),
            Edge::PolicyHang => self.hang(scene),
            Edge::GiveUp => self.give_up(scene),
            Edge::VtRoundTrip | Edge::Hotplug => unreachable!("not an e2e edge: {edge:?}"),
        }
    }

    fn lock(&mut self, scene: &mut dyn EdgeScene) {
        self.locker.lock_session().expect("a lock");
        let locked = poll(HOST_TIMEOUT, POLL, || {
            self.locker.roundtrip_blocking().expect("a round trip");
            self.locker.is_locked().then_some(())
        });
        assert!(locked.is_some(), "the session is not locked");
        scene.during(Edge::Lock);
        self.locker.unlock_session().expect("an unlock");
        self.locker.roundtrip_blocking().expect("a round trip");
    }

    fn dpms(&mut self, scene: &mut dyn EdgeScene) {
        let power = |on| Request::OutputPower {
            output: OutputSelector::All,
            on,
        };
        assert_unsupported(&self.ipc.ask(&power(false)), "kokectl output power off");
        for output in self.powerless.output_names() {
            let control = self.powerless.output_power(&output).expect("a control");
            self.powerless.set_output_power_mode(control, POWER_OFF);
            let told = poll(HOST_TIMEOUT, POLL, || {
                self.powerless.roundtrip_blocking().expect("a round trip");
                let events = self.powerless.output_power_events(control);
                (events.len() >= 2).then_some(events)
            });
            assert_eq!(
                told,
                Some(vec![
                    OutputPowerEvent::Mode(POWER_ON),
                    OutputPowerEvent::Failed
                ]),
                "{output}: a control that asked off is told failed"
            );
            self.powerless.destroy_output_power(control);
        }
        scene.during(Edge::Dpms);
        assert_unsupported(&self.ipc.ask(&power(true)), "kokectl output power on");
        self.powerless.roundtrip_blocking().expect("a round trip");
    }

    /// Injects a loss, [`LOSS_SPACING`] after the last one kokewm logged, and waits for
    /// kokewm's next rebuild: the one after those it logged before, whoever injected them (an
    /// earlier rig, a shape).
    fn lose(&mut self, scene: &mut dyn EdgeScene) {
        loop {
            let wait = self.pacer.wait(losses(&self.kokewm.log()), now());
            if wait.is_zero() {
                break;
            }
            std::thread::sleep(wait);
        }
        let next = rebuilds(&self.kokewm.log()) + 1;
        assert_eq!(
            self.ipc.ask(&Request::DebugGpuLost),
            Response::Ok(Value::Null),
            "debug gpu-lost (kokewm needs --debug-allow-gpu-lost)"
        );
        scene.during(Edge::DeviceLoss);
        let mut seen = 0;
        let rebuilt = poll(HOST_TIMEOUT, POLL, || {
            seen = rebuilds(&self.kokewm.log());
            (seen >= next).then_some(())
        });
        assert!(
            rebuilt.is_some(),
            "the rebuild `{RECOVERED}{next}`: the last was {seen} within {HOST_TIMEOUT:?}"
        );
        // Its loss is logged now, if not before: the spacing runs from here at the latest.
        self.pacer.wait(losses(&self.kokewm.log()), now());
    }

    fn hang(&mut self, scene: &mut dyn EdgeScene) {
        let host = *self.host_pids().last().expect("a policy host");
        let (cuts, hellos) = (
            self.count(|l| l.contains(CUT)),
            self.count(|l| l.contains(HELLO)),
        );
        // An earlier host may have had the same pid: its lines are counted before.
        let pid = format!("pid={host} ");
        let pid = pid.as_str();
        let of_pid = |mark: &'static str| move |l: &str| l.contains(mark) && l.contains(pid);
        let (kills, exits) = (self.count(of_pid(KILLED)), self.count(of_pid(EXITED)));
        let stopped = Stopped::new(self.host(host).expect("the latest host lives"));
        scene.during(Edge::PolicyHang);
        self.wait_for("the cut", cuts + 1, |l| l.contains(CUT));
        self.wait_for("the stopped host's kill", kills + 1, of_pid(KILLED));
        self.wait_for("the killed host's exit", exits + 1, of_pid(EXITED));
        stopped.gone();
        self.wait_for("the next host's hello", hellos + 1, |l| l.contains(HELLO));
    }

    /// Kills each host kokewm starts (by its place in the order: an ended host's pid may be
    /// the next one's) until the Supervisor gives up; the hosts before the current one ended
    /// already. The scene's [`EdgeScene::before_give_up`] runs before the kills, with the
    /// current host stopped (I3-1); its `during` the GiveUp once kokewm gave up, as for every
    /// other edge while it holds.
    fn give_up(&mut self, scene: &mut dyn EdgeScene) {
        let started = self.host_pids();
        let mut kills = HostKills::default();
        kills.due(&started[..started.len().saturating_sub(1)]);
        let current = *started.last().expect("a policy host");
        let stopped = Stopped::new(self.host(current).expect("the latest host lives"));
        scene.before_give_up();
        let mut killed = Vec::new();
        let gave_up = poll(HOST_TIMEOUT * 2, POLL, || {
            if self.count(|l| l.contains(GAVE_UP)) > 0 {
                return Some(());
            }
            for &pid in kills.due(&self.host_pids()) {
                assert!(
                    killed.len() < MOST_KILLS,
                    "the Supervisor did not give up after {MOST_KILLS} kills"
                );
                // The host's exit is the failure the Supervisor counts; it may be gone already.
                if let Some(host) = self.host(pid) {
                    host.signal(Signal::KILL);
                }
                killed.push(pid);
            }
            None
        });
        assert!(gave_up.is_some(), "no `{GAVE_UP}` after killing {killed:?}");
        stopped.gone();
        scene.during(Edge::GiveUp);
    }

    /// The host of `pid`, while it lives as kokewm's child.
    fn host(&self, pid: Pid) -> Option<HostProcess> {
        HostProcess::of(pid, self.kokewm.pid())
    }

    /// The pids of the policy hosts kokewm started, in order.
    fn host_pids(&self) -> Vec<Pid> {
        self.kokewm
            .log()
            .lines()
            .filter(|l| l.contains(STARTED) && l.contains(SERVICE))
            .map(|l| {
                let pid = l
                    .split_once(" pid=")
                    .and_then(|(_, rest)| rest.split_whitespace().next())
                    .and_then(|pid| pid.parse().ok())
                    .unwrap_or_else(|| panic!("no pid in {l:?}"));
                Pid::from_raw(pid)
            })
            .collect()
    }

    fn count(&self, matches: impl Fn(&str) -> bool) -> usize {
        self.kokewm.log().lines().filter(|l| matches(l)).count()
    }

    /// Waits until kokewm's log has `n` lines that `matches`.
    fn wait_for(&self, what: &str, n: usize, matches: impl Fn(&str) -> bool) {
        let mut seen = 0;
        let done = poll(HOST_TIMEOUT, POLL, || {
            seen = self.count(&matches);
            (seen >= n).then_some(())
        });
        assert!(
            done.is_some(),
            "{what}: {seen} of {n} within {HOST_TIMEOUT:?}"
        );
    }
}

/// How many device rebuilds kokewm logged in `log`: the `n` of its last `gpu recovered` line.
fn rebuilds(log: &str) -> usize {
    log.lines()
        .rev()
        .find_map(|l| {
            let (_, rest) = l.split_once(RECOVERED)?;
            rest.split_whitespace().next()?.parse().ok()
        })
        .unwrap_or(0)
}

fn assert_unsupported(response: &Response, what: &str) {
    assert!(
        matches!(
            response,
            Response::Error {
                code: ErrorCode::Unsupported,
                ..
            }
        ),
        "{what}: {response:?}"
    );
}

/// The counts of the census kinds of the shell.
pub(crate) fn shell_counts(ipc: &Ipc) -> Vec<(&'static str, u64)> {
    let census = ipc.census();
    SHELL_KINDS
        .iter()
        .map(|&kind| (kind, census.get(kind).map_or(0, |k: &Kind| k.count)))
        .collect()
}

/// Waits until the census kinds of the shell count `counts` again.
///
/// # Panics
/// If they do not within the told timeout.
pub(crate) fn expect_counts(ipc: &Ipc, what: &str, counts: &[(&'static str, u64)]) {
    let mut now = Vec::new();
    let back = poll(crate::shell_bound::TOLD_TIMEOUT, POLL, || {
        now = shell_counts(ipc);
        (now == counts).then_some(())
    });
    assert!(
        back.is_some(),
        "{what}: the shell's census is {now:?} where {counts:?} was due"
    );
}

/// How many losses kokewm logged in `log`, whoever injected them.
fn losses(log: &str) -> usize {
    log.lines().filter(|l| l.contains(LOST)).count()
}

#[expect(
    clippy::disallowed_methods,
    reason = "e2e tests wait for real processes; nothing is injected into them"
)]
fn now() -> Instant {
    Instant::now()
}

/// When the next loss may be injected: [`LOSS_SPACING`] after the moment the pacer first saw
/// kokewm's latest loss logged (a loss is logged before its rebuild, and at or before the moment
/// it is seen), so that no two losses come closer than the spacing, whoever injected the
/// earlier one.
#[derive(Debug, Default)]
struct LossPacer {
    seen: usize,
    since: Option<Instant>,
}

impl LossPacer {
    /// kokewm has logged `losses` losses as of `now`: how long to wait before the next.
    fn wait(&mut self, losses: usize, now: Instant) -> Duration {
        if losses > self.seen {
            self.seen = losses;
            self.since = Some(now);
        }
        self.since.map_or(Duration::ZERO, |since| {
            (since + LOSS_SPACING).saturating_duration_since(now)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use super::{
        Edge, LOSS_SPACING, LossPacer, OrderError, Place, TTY_COMBINATIONS, check_order, losses,
        now, rebuilds,
    };

    /// Every edge of F1's row has a place: an e2e session, or a GPU tests' file of the TTY that
    /// is there.
    #[test]
    fn every_edge_of_f1_has_a_place_that_is_there() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let tty: Vec<Edge> = Edge::ALL
            .into_iter()
            .filter(|edge| match edge.place() {
                Place::E2e => false,
                Place::TtyGpuTests(file) => {
                    assert!(root.join(file).is_file(), "{edge:?}: no {file}");
                    true
                }
            })
            .collect();
        assert_eq!(tty, [Edge::VtRoundTrip, Edge::Hotplug]);
    }

    /// The TTY's rows (4b): each edge of the TTY's, and DPMS (which e2e sessions cannot do),
    /// has its test of the shell's clients in the TTY's combinations file.
    #[test]
    fn the_ttys_edges_have_their_tests_in_its_combinations() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let file = root.join(TTY_COMBINATIONS);
        let text =
            std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        for edge in Edge::ALL {
            let tty = matches!(edge.place(), Place::TtyGpuTests(_));
            match edge.tty_test() {
                Some(test) => assert!(
                    text.contains(&format!("#[test]\nfn {test}()")),
                    "{edge:?}: no test {test} in {TTY_COMBINATIONS}"
                ),
                None => assert!(!tty, "{edge:?} runs on the TTY alone and has no test"),
            }
        }
    }

    /// A loss is injected [`LOSS_SPACING`] after the moment the pacer first saw kokewm's
    /// latest one logged, whoever injected it: one logged before the pacer was made counts from
    /// its first look, and nothing is due before any loss.
    #[test]
    fn the_spacing_runs_from_the_last_loss_seen_whoever_injected_it() {
        let t0 = now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut fresh = LossPacer::default();
        assert_eq!(fresh.wait(0, at(0)), Duration::ZERO, "no loss yet");

        let mut late = LossPacer::default();
        assert_eq!(
            late.wait(2, at(0)),
            LOSS_SPACING,
            "two losses before the pacer"
        );
        assert_eq!(
            late.wait(2, at(600)),
            LOSS_SPACING - Duration::from_millis(600)
        );
        assert_eq!(late.wait(2, at(1100)), Duration::ZERO);
        assert_eq!(
            late.wait(3, at(1200)),
            LOSS_SPACING,
            "another one, injected by someone else"
        );
        assert_eq!(late.wait(3, at(2400)), Duration::ZERO);
    }

    /// The losses counted are kokewm's `gpu lost` lines, not its give-up.
    #[test]
    fn the_losses_are_the_lines_of_a_loss() {
        let log = "\
2026-10-09T01:15:11.400000Z  WARN kokewm_core::app::recovery: gpu lost cause=Injected
2026-10-09T01:15:12.400000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 epoch=6
2026-10-09T01:15:13.400000Z  WARN kokewm_core::app::recovery: gpu lost cause=Injected
2026-10-09T01:15:13.500000Z ERROR kokewm_core::app::recovery: gpu lost too often cause=Injected rebuilds=1
";
        assert_eq!(losses(log), 2);
        assert_eq!(losses(""), 0);
    }

    /// An e2e run takes no edge of the TTY's, and no edge that needs a host after a GiveUp.
    #[test]
    fn a_run_takes_e2e_edges_and_none_that_needs_a_host_after_a_give_up() {
        use Edge::{DeviceLoss, Dpms, GiveUp, Hotplug, Lock, PolicyHang, VtRoundTrip};
        assert_eq!(
            check_order(&[Lock, Dpms, DeviceLoss, PolicyHang, GiveUp, Lock, DeviceLoss]),
            Ok(())
        );
        assert_eq!(
            check_order(&[Lock, VtRoundTrip]),
            Err(OrderError::NotInE2e(VtRoundTrip))
        );
        assert_eq!(check_order(&[Hotplug]), Err(OrderError::NotInE2e(Hotplug)));
        assert_eq!(
            check_order(&[GiveUp, Lock, PolicyHang]),
            Err(OrderError::AfterGiveUp(PolicyHang))
        );
        assert_eq!(
            check_order(&[GiveUp, GiveUp]),
            Err(OrderError::AfterGiveUp(GiveUp))
        );
    }

    /// The rebuilds counted are kokewm's own `n`, so that a rig waits for the next one after
    /// those logged before it (by another rig, or before it was made).
    #[test]
    fn the_rebuilds_are_the_n_of_the_last_recovered_line() {
        assert_eq!(rebuilds(""), 0);
        let log = "\
2026-10-09T01:15:10.400000Z  INFO kokewm_core::app::recovery: gpu recovered n=1 epoch=5 outcome=idle devices=1
2026-10-09T01:15:11.400000Z  WARN kokewm_core::app::recovery: gpu lost cause=injected
2026-10-09T01:15:12.400000Z  INFO kokewm_core::app::recovery: gpu recovered n=2 epoch=6 outcome=idle devices=1
2026-10-09T01:15:13.400000Z  INFO kokewm_core::app::recovery: gpu recovered n=12
";
        assert_eq!(rebuilds(log), 12);
        assert_eq!(rebuilds(&log[..log.find("n=12").expect("a mark")]), 2);
    }
}

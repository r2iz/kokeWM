// SPDX-License-Identifier: GPL-3.0-or-later
//! The C# default policy as kokeWM's policy process (M2 W7; m2-plan 6.4 `nested_policy_cs`,
//! 7.6 s6-policy): the nested kokewm starts the host that `scripts/check-cs.sh` built
//! (`KOKEWM_E2E_POLICY_HOST`, which `scripts/check-gpu.sh` passes) as its `[policy] host`,
//! in the harness's sandbox. The host places the new windows, calls back on its workspace
//! keys (Ctrl+Super+arrows through the injector), and its Supervisor brings it back after
//! a crash (killed by the pid kokewm logged) or after kokewm cut it for not answering (and
//! killed it, stopped, when it did not take the SIGTERM); in between, FloatingPolicy decides
//! and no window moves. The host started again finds its workspaces in the windows' tags.
//!
//! The launcher (the host that builds a policy's source, `KOKEWM_E2E_POLICY_LAUNCHER`) builds
//! the default policy kokeWM copied into the configuration directory, and each save of it
//! (m3-plan H5); without the places kokeWM tells it, it reads nothing of the sandbox's
//! `XDG_CONFIG_HOME` and serves its built-in policy.
//!
//! Where a window is shows through the pointer: the test client learns where on which of its
//! windows the host's pointer is. The host is sway's 1920x1080 output, which kokeWM's window
//! fills at (0, 0); new windows cascade from the top left in steps of 32, a hidden window
//! (on a workspace not shown) taking no step. The tests wait on kokewm's log marks and on
//! what the client received, with deadlines.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use kokewm_core::testkit::client::{ClientSurface, ClientToplevel, TestClient};
use kokewm_core::testkit::input_codes::{
    KEY_LEFT, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_RIGHT, KEY_TAB,
};
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::unistd::Pid;
use rustix::process::Signal;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::host_process::{HostProcess, Stopped};
use crate::input_client::InputClient;
use crate::kokewm::Launch;
use crate::nested_input::session_with_input_launched;
use crate::nested_session::NestedSession;
use crate::sway::STILL_ANIMATIONS;

/// The variable that names the C# default host's dll (scripts/check-gpu.sh passes the one
/// scripts/check-cs.sh built).
const HOST_VAR: &str = "KOKEWM_E2E_POLICY_HOST";
/// The variable that names the C# launcher's dll, the host that builds a policy's source
/// (scripts/check-gpu.sh passes the one scripts/check-cs.sh built).
pub(crate) const LAUNCHER_VAR: &str = "KOKEWM_E2E_POLICY_LAUNCHER";
/// What kokewm logs when it starts the policy host (with its pid), when the host said
/// hello, when the policy declared its key bindings (with how many it refused), when a
/// request was not answered in time, when FloatingPolicy decides in the host's stead, when
/// it cuts the host, and when it kills a service that did not take its SIGTERM.
const STARTED: &str = "started client";
const SERVICE: &str = "service=PolicyHost";
pub(crate) const HELLO: &str = "the policy host said hello";
const DECLARED: &str = "the policy declared its key bindings";
const MISSED: &str = "the policy did not answer a request in time";
pub(crate) const FALLBACK: &str = "FloatingPolicy decides";
const CUT: &str = "cutting the policy host";
const KILLED: &str = "a service did not exit after SIGTERM; killing it";
/// The size of the test windows.
pub(crate) const WINDOW: (i32, i32) = (200, 150);
/// How long the host may take to start (or to start again, after the Supervisor's backoff)
/// and say hello, and kokewm to cut a host that stopped answering.
const HOST_TIMEOUT: Duration = Duration::from_secs(30);
/// The lines of the host's output a failure shows.
const HOST_TAIL: usize = 40;
const POLL: Duration = Duration::from_millis(20);

/// A nested session whose kokewm runs the C# default policy host, and a client of it.
pub(crate) struct CsPolicy {
    pub(crate) s: NestedSession,
    pub(crate) c: InputClient,
    host_log: PathBuf,
}

/// How kokewm and its C# host are set up beyond the defaults of [`CsPolicy::start`].
pub(crate) struct CsSetup<'a> {
    /// The host's dll.
    pub(crate) dll: PathBuf,
    /// Added to `[policy]` (after `host`).
    pub(crate) policy: &'a str,
    /// The `[animations]` table (and what follows it): [`STILL_ANIMATIONS`] by default.
    pub(crate) animations: &'a str,
    /// A file whose content each start of the host takes as its highest version of the
    /// contract (`KOKE_POLICY_HIGHEST_VERSION`; empty: every version it speaks).
    pub(crate) highest_version: Option<&'a Path>,
    /// Added to kokewm's arguments (after `--config-dir`, `<artifacts>/config`).
    pub(crate) args: &'a [&'a str],
    /// How kokewm is started (which build, among others).
    pub(crate) launch: Launch,
    /// Whose the switcher's keys (Alt+Tab and Alt+Shift+Tab) are.
    pub(crate) switcher_keys: SwitcherKeys,
}

/// Whose the switcher's default keys (Alt+Tab and Alt+Shift+Tab) are in a session.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SwitcherKeys {
    /// The policy's: config.toml gives them back to it (its cycle).
    Policy,
    /// kokewm's, as an installed session has them: once a declared switcher can open (the
    /// default package's), its default bindings open it and take the keys of the policy's
    /// two bindings of them (logged without a warning; the policy's declaration itself is
    /// taken whole).
    Kokewm,
}

impl CsSetup<'_> {
    /// The default host, the defaults.
    pub(crate) fn default_host() -> Self {
        Self {
            dll: host_dll(HOST_VAR),
            policy: "",
            animations: STILL_ANIMATIONS,
            highest_version: None,
            args: &[],
            launch: Launch::default(),
            switcher_keys: SwitcherKeys::Policy,
        }
    }
}

impl CsPolicy {
    /// Starts sway with its input devices and kokewm with the C# host as its policy, waits
    /// until the host said hello and declared its bindings, and connects a client.
    pub(crate) fn start(artifacts: Artifacts) -> Self {
        Self::start_set_up(artifacts, &CsSetup::default_host(), |_| {})
    }

    /// As [`Self::start`], with the host `dll`, `policy` added to `[policy]` (after `host`),
    /// `args` added to kokewm's (after `--config-dir`, `<artifacts>/config`), and `prepare`
    /// run on sway's session before kokewm starts.
    fn start_with(
        artifacts: Artifacts,
        dll: &Path,
        policy: &str,
        args: &[&str],
        prepare: impl FnOnce(&crate::sway::HeadlessSway),
    ) -> Self {
        let setup = CsSetup {
            dll: dll.to_owned(),
            policy,
            args,
            ..CsSetup::default_host()
        };
        Self::start_set_up(artifacts, &setup, prepare)
    }

    /// As [`Self::start`], set up as `setup` says, with `prepare` run on sway's session
    /// before kokewm starts. The configuration directory may already hold what the test put
    /// there (the UI sample's source).
    pub(crate) fn start_set_up(
        artifacts: Artifacts,
        setup: &CsSetup<'_>,
        prepare: impl FnOnce(&crate::sway::HeadlessSway),
    ) -> Self {
        let host_log = artifacts.path("policy-host.log");
        let tmp = artifacts.path("policy-host-tmp");
        fs::create_dir(&tmp).expect("the host's temporary directory");
        let config = artifacts.path("config");
        fs::create_dir_all(&config).expect("kokewm's configuration directory");
        let bindings = match setup.switcher_keys {
            SwitcherKeys::Policy => SWITCHER_KEYS_TO_POLICY,
            SwitcherKeys::Kokewm => "",
        };
        fs::write(
            config.join("config.toml"),
            kokewm_config_with(&setup.dll, &tmp, &host_log, setup.highest_version, bindings)
                + setup.policy
                + setup.animations,
        )
        .expect("kokewm's configuration");
        let config = config.to_str().expect("a UTF-8 path").to_owned();
        let mut all = vec!["--config-dir", &config];
        all.extend_from_slice(setup.args);
        let s = session_with_input_launched(artifacts, &all, setup.launch, prepare);
        let c = InputClient::connect(&s.kokewm);
        let p = Self { s, c, host_log };
        p.wait_for_host(1);
        p
    }

    /// Waits until the host has said hello `n` times in all and declared its bindings after
    /// the latest: its keys are kokewm's from then, every one of them (kokewm refused none,
    /// which `BindingsRefused` told the host).
    pub(crate) fn wait_for_host(&self, n: usize) {
        self.wait_for("the host's hellos", n, |l| l.contains(HELLO));
        self.wait_for("the host's bindings", n, |l| l.contains(DECLARED));
        let log = self.s.kokewm.log();
        let refused: Vec<&str> = log
            .lines()
            .filter(|l| l.contains(DECLARED) && !l.contains(" refused=0"))
            .collect();
        assert!(refused.is_empty(), "kokewm refused bindings: {refused:#?}");
    }

    /// The pids of the host's processes kokewm started, in order.
    pub(crate) fn host_pids(&self) -> Vec<Pid> {
        self.s
            .kokewm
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

    /// The `n`th host kokewm started (0 the first), held by a pidfd (`host_process`) opened
    /// while it is kokewm's child: no signal of the test reaches a process that took the pid
    /// of a host that ended (M8 R's C9-1).
    ///
    /// # Panics
    /// If that host cannot be opened as kokewm's child: it ended and was reaped (one that
    /// ended and is not reaped yet still opens, and a signal reaches nothing).
    pub(crate) fn live_host(&self, n: usize) -> HostProcess {
        let pid = self.host_pids()[n];
        HostProcess::of(pid, self.s.kokewm.pid())
            .unwrap_or_else(|| panic!("host {n} (pid {pid}) ended before the test signalled it"))
    }

    /// Kills the `n`th host kokewm started as a crash would (SIGKILL, through
    /// [`Self::live_host`]), and waits for the Supervisor's line of its exit: one more than
    /// before the kill, as an earlier host may have had its pid. Returns its pid.
    pub(crate) fn kill_host(&self, n: usize) -> Pid {
        let pid = self.host_pids()[n];
        let exited = format!("pid={pid} ");
        let exit = |l: &str| l.contains("service exited") && l.contains(&exited);
        let before = self.count(exit);
        assert!(self.live_host(n).signal(Signal::KILL), "the host is killed");
        self.wait_for("the killed host's exit", before + 1, exit);
        pid
    }

    /// How many lines of kokewm's log so far `matches`.
    pub(crate) fn count(&self, matches: impl Fn(&str) -> bool) -> usize {
        self.s.kokewm.log().lines().filter(|l| matches(l)).count()
    }

    /// Waits until kokewm's log has `n` lines that `matches`.
    pub(crate) fn wait_for(&self, what: &str, n: usize, matches: impl Fn(&str) -> bool) {
        let mut seen = 0;
        let done = poll(HOST_TIMEOUT, POLL, || {
            seen = self.count(&matches);
            (seen >= n).then_some(())
        });
        assert!(
            done.is_some(),
            "{what}: {seen} of {n} within {HOST_TIMEOUT:?}\n{}",
            self.host_tail()
        );
    }

    /// How many requests the policy did not answer in time so far.
    pub(crate) fn missed(&self) -> usize {
        self.count(|l| l.contains(MISSED))
    }

    /// The last lines of the host's output, and where the whole of it is.
    pub(crate) fn host_tail(&self) -> String {
        let output = fs::read_to_string(&self.host_log).unwrap_or_default();
        let lines: Vec<&str> = output.lines().collect();
        format!(
            "--- the policy host's output, last lines ({}):\n{}",
            self.host_log.display(),
            lines[lines.len().saturating_sub(HOST_TAIL)..].join("\n")
        )
    }

    /// Presses Ctrl+Super and the arrow `key`: the host's workspace keys.
    pub(crate) fn switch_workspace(&mut self, key: u32) {
        self.s
            .sway
            .input()
            .key_combo(&[KEY_LEFTCTRL, KEY_LEFTMETA, key])
            .expect("Ctrl+Super and an arrow");
    }

    /// Checks that `toplevel`'s corner is at `corner` of the output and nothing covers its
    /// point 10 pixels in from it: the host's pointer goes there and lands on the toplevel.
    pub(crate) fn expect_corner(&mut self, toplevel: ClientToplevel, corner: (f64, f64)) {
        self.expect_under(toplevel, (corner.0 + 10.0, corner.1 + 10.0), (10.0, 10.0));
    }

    /// Checks that the host's pointer at `at` lands on `toplevel` at `local`.
    pub(crate) fn expect_under(
        &mut self,
        toplevel: ClientToplevel,
        at: (f64, f64),
        local: (f64, f64),
    ) {
        self.s
            .sway
            .input()
            .pointer_at(at.0, at.1)
            .expect("a motion");
        self.c.until(
            &format!("the pointer at {at:?} is on {toplevel:?} at {local:?}"),
            |c| pointer_on(c, toplevel, local),
        );
    }
}

/// The C# launcher's dll (the host that builds a policy's source), which must exist.
pub(crate) fn launcher_dll() -> PathBuf {
    host_dll(LAUNCHER_VAR)
}

/// The C# host's dll that `var` names, which must exist.
pub(crate) fn host_dll(var: &str) -> PathBuf {
    let Some(dll) = std::env::var_os(var) else {
        panic!("{var} is not set: run e2e through scripts/check-gpu.sh");
    };
    let dll = PathBuf::from(dll);
    assert!(
        dll.is_file(),
        "{} is not built: run scripts/check-cs.sh first",
        dll.display()
    );
    let path = std::env::var_os("PATH").unwrap_or_default();
    assert!(
        std::env::split_paths(&path).any(|dir| dir.join("dotnet").is_file()),
        "install dotnet (the C# host runs on it)"
    );
    dll
}

/// kokewm's configuration: neither input method nor X display, the switcher's default keys
/// (Alt+Tab and Alt+Shift+Tab, m4-plan E13) given back to the policy, whose cycle these
/// tests drive and whose every binding kokewm takes, and the C# host `dll` as the policy,
/// with .NET's diagnostics off and its temporary files in `tmp` (never /tmp), printing to
/// `log`, which each instance appends to; with `highest_version`, each instance offers the
/// versions of the contract up to the one that file holds when it starts. `sh` execs
/// `dotnet`, so that the pid kokewm logs is the host's. `[policy]` is the last table: more
/// of its keys may follow.
pub(crate) fn kokewm_config(
    dll: &Path,
    tmp: &Path,
    log: &Path,
    highest_version: Option<&Path>,
) -> String {
    kokewm_config_with(dll, tmp, log, highest_version, SWITCHER_KEYS_TO_POLICY)
}

/// config.toml's `[bindings]` that give the switcher's default keys back to the policy.
const SWITCHER_KEYS_TO_POLICY: &str =
    "[bindings]\n\"Alt+Tab\" = \"none\"\n\"Alt+Shift+Tab\" = \"none\"\n\n";

/// As [`kokewm_config`], with `bindings` (config.toml's tables before `[policy]`) in place of
/// [`SWITCHER_KEYS_TO_POLICY`].
fn kokewm_config_with(
    dll: &Path,
    tmp: &Path,
    log: &Path,
    highest_version: Option<&Path>,
    bindings: &str,
) -> String {
    let script = "export DOTNET_EnableDiagnostics=0 TMPDIR=\"$1\"; \
                  if [ -n \"$4\" ]; then KOKE_POLICY_HIGHEST_VERSION=$(cat \"$4\"); \
                  export KOKE_POLICY_HIGHEST_VERSION; fi; exec dotnet \"$2\" >>\"$3\" 2>&1";
    let argv = [
        "sh",
        "-c",
        script,
        "policy-host",
        utf8(tmp),
        utf8(dll),
        utf8(log),
        highest_version.map_or("", utf8),
    ];
    let host: Vec<String> = argv.iter().map(|arg| toml_string(arg)).collect();
    format!(
        "[ime]\nenabled = false\n\n[xwayland]\nenabled = false\n\n{bindings}[policy]\nhost = [{}]\n",
        host.join(", ")
    )
}

fn utf8(path: &Path) -> &str {
    path.to_str().expect("a UTF-8 path")
}

/// `s` as a TOML basic string.
fn toml_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// Whether the pointer is on `toplevel` at (`x`, `y`) of it, to wl_fixed's precision.
fn pointer_on(client: &TestClient, toplevel: ClientToplevel, (x, y): (f64, f64)) -> bool {
    client.pointer_position().is_some_and(|(on, (px, py))| {
        on == Some(toplevel) && (px - x).abs() <= 1.0 / 256.0 && (py - y).abs() <= 1.0 / 256.0
    })
}

/// Whether `toplevel` is on an output (shown).
pub(crate) fn shown(client: &TestClient, toplevel: ClientToplevel) -> bool {
    !client.entered_output_names(toplevel).is_empty()
}

/// m2-plan W7: the C# host places the new windows (each answered in time), its workspace
/// key calls back and switches (Ctrl+Super+Right hides the windows of the first workspace,
/// a window opened there stays on the second, Ctrl+Super+Left shows the first again with
/// its front window focused). Killed by the pid kokewm logged, as a crash would, the host
/// hands over to FloatingPolicy and the Supervisor starts it again; no window moved, and
/// the new host has the whole state, the workspace layout too (the windows' tags kokeWM
/// kept): its keys switch to the second workspace, whose window it never saw mapped, and
/// back to the first.
#[test]
fn nested_policy_cs_places_switches_and_comes_back() {
    let mut p = CsPolicy::start(Artifacts::new(
        "nested_policy_cs_places_switches_and_comes_back",
    ));
    let a = p.c.map(WINDOW);
    let b = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    p.expect_under(b, (100.0, 100.0), (68.0, 68.0));
    assert_eq!(p.missed(), 0, "the host placed both windows in time");

    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second workspace shows neither window", |c| {
        !shown(c, a) && !shown(c, b) && c.keyboard_focus().is_none()
    });
    let on_second = p.c.map(WINDOW);
    p.expect_corner(on_second, (0.0, 0.0));
    p.switch_workspace(KEY_LEFT);
    p.c.until(
        "the first workspace is back, its front window focused",
        |c| {
            shown(c, a)
                && shown(c, b)
                && !shown(c, on_second)
                && c.keyboard_focus() == Some(ClientSurface::Toplevel(b))
        },
    );
    assert_eq!(p.missed(), 0, "the host answered every request in time");

    let first = p.kill_host(0);
    p.wait_for("FloatingPolicy's turn", 1, |l| l.contains(FALLBACK));
    p.wait_for_host(2);
    let second = p.host_pids()[1];
    assert_ne!(second, first, "a new host");

    p.expect_corner(a, (0.0, 0.0));
    p.expect_under(b, (100.0, 100.0), (68.0, 68.0));
    p.switch_workspace(KEY_RIGHT);
    p.c.until(
        "the new host's second workspace shows the window opened there, alone",
        |c| !shown(c, a) && !shown(c, b) && shown(c, on_second),
    );
    p.expect_corner(on_second, (0.0, 0.0));
    p.switch_workspace(KEY_LEFT);
    p.c.until(
        "its first workspace is back, its front window focused",
        |c| {
            shown(c, a)
                && shown(c, b)
                && !shown(c, on_second)
                && c.keyboard_focus() == Some(ClientSurface::Toplevel(b))
        },
    );
    assert_eq!(p.missed(), 0, "the new host answered every request in time");
    p.s.close_from_host();
}

/// m2-plan W7 and 7.6 (s6-policy): a host that stops answering (stopped with SIGSTOP, by
/// the pid kokewm logged) while the second workspace is shown. New windows still map, each
/// placed by FloatingPolicy at its request's deadline; kokewm cuts the host, and until it is
/// back FloatingPolicy decides: the host's Alt+Shift+Tab is FloatingPolicy's cycle, which
/// reaches the window on the first workspace (from the contract's stage 2, by switching the
/// output to that workspace's group, which hides the windows of the second, those placed while the host was stopped among them). The stopped host
/// cannot take the SIGTERM of the cut: kokewm kills it `KILL_AFTER` (5 s) later (15.2's D7
/// note), the Supervisor starts it again, and the new host places the next window on the
/// first workspace's cascade, where only the first window takes a step.
#[test]
fn nested_policy_cs_a_host_that_stops_answering_is_cut() {
    let mut p = CsPolicy::start(Artifacts::new(
        "nested_policy_cs_a_host_that_stops_answering_is_cut",
    ));
    let a = p.c.map(WINDOW);
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second workspace is shown", |c| !shown(c, a));

    let stopped = Stopped::new(p.live_host(0));
    let b = p.c.map(WINDOW);
    assert_eq!(p.missed(), 1, "FloatingPolicy placed it at the deadline");
    let c = p.c.map(WINDOW);
    let d = p.c.map(WINDOW);
    p.wait_for("the cut", 1, |l| l.contains(CUT));
    p.wait_for("FloatingPolicy's turn", 1, |l| l.contains(FALLBACK));
    p.expect_corner(b, (0.0, 0.0));
    p.expect_under(c, (50.0, 180.0), (18.0, 148.0));
    p.expect_under(d, (250.0, 200.0), (186.0, 136.0));

    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_TAB])
        .expect("Alt+Shift+Tab");
    p.c.until(
        "the cycle shows the first workspace's window, focused",
        |c| shown(c, a) && c.keyboard_focus() == Some(ClientSurface::Toplevel(a)),
    );
    p.expect_corner(a, (0.0, 0.0));
    p.c.until("the second workspace's group is hidden", |client| {
        [b, c, d].into_iter().all(|w| !shown(client, w))
    });

    let pid = |l: &str, host: Pid| l.contains(&format!("pid={host} "));
    let host = p.host_pids()[0];
    p.wait_for("the stopped host's kill", 1, |l| {
        l.contains(KILLED) && pid(l, host)
    });
    p.wait_for("the killed host's exit", 1, |l| {
        l.contains("service exited") && pid(l, host)
    });
    stopped.gone();
    p.wait_for_host(2);
    let missed = p.missed();
    let e = p.c.map(WINDOW);
    p.expect_corner(e, (32.0, 32.0));
    assert_eq!(p.missed(), missed, "the new host placed the window in time");
    p.s.close_from_host();
}

/// What the launcher logs as a generation built from a source starts its trial.
pub(crate) const ON_TRIAL: &str = "runs, on trial";
/// The default policy's placement, as the skel's `Default.cs` has it.
const DEFAULT_PLACEMENT: &str = ".Place(Placement.OverParent().Or(Placement.Cascade()))";

/// The repository's `data/`, laid out as an installed kokeWM's data directory (its skel).
pub(crate) fn repository_data() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../data")
        .canonicalize()
        .expect("the repository's data")
}

impl CsPolicy {
    /// How many lines of the host's output so far `matches`.
    pub(crate) fn host_count(&self, matches: impl Fn(&str) -> bool) -> usize {
        fs::read_to_string(&self.host_log)
            .unwrap_or_default()
            .lines()
            .filter(|l| matches(l))
            .count()
    }

    /// Waits until the host's output has `n` lines that `matches`.
    pub(crate) fn wait_for_host_line(&self, what: &str, n: usize, matches: impl Fn(&str) -> bool) {
        let mut seen = 0;
        let done = poll(HOST_TIMEOUT, POLL, || {
            seen = self.host_count(&matches);
            (seen >= n).then_some(())
        });
        assert!(
            done.is_some(),
            "{what}: {seen} of {n} within {HOST_TIMEOUT:?}\n{}",
            self.host_tail()
        );
    }

    /// The host's status file (`KOKE_POLICY_STATUS`): the display's, in the session's runtime
    /// directory.
    fn status_file(&self) -> PathBuf {
        self.s
            .sway
            .dir(SandboxDir::Runtime)
            .join(format!("kokewm-{}", self.s.kokewm.socket()))
            .join("policy-status.json")
    }

    fn status(&self) -> String {
        fs::read_to_string(self.status_file()).unwrap_or_default()
    }

    /// Waits until the status file `holds` what it should.
    pub(crate) fn wait_for_status(&self, what: &str, holds: impl Fn(&str) -> bool) {
        let done = poll(HOST_TIMEOUT, POLL, || holds(&self.status()).then_some(()));
        assert!(
            done.is_some(),
            "{what}: the status is {:?}\n{}",
            self.status(),
            self.host_tail()
        );
    }
}

/// m3-plan H5 (3.32, 4.5, and K2's copy): an installed kokeWM's session (its data, state and
/// cache directories given) whose `[policy] source` is `"policy"` copies the skel's default
/// policy into `policy/` of its configuration directory, and tells the launcher its places;
/// the launcher builds it and swaps it in, and builds each save: the default policy edited to
/// place new windows elsewhere places the next one there, and a save that does not compile
/// is said in the status file of the display while the edited policy goes on. Then a session
/// given `--config-dir` alone tells the launcher no source, state or cache: the host reads
/// nothing under the sandbox's `XDG_CONFIG_HOME` (a policy there would place windows
/// elsewhere), writes nothing under its `XDG_STATE_HOME` or `XDG_CACHE_HOME`, and serves its
/// built-in policy.
#[test]
fn nested_policy_hot_reload() {
    let launcher = host_dll(LAUNCHER_VAR);
    let artifacts = Artifacts::new("nested_policy_hot_reload");
    let [state, cache] = ["state", "cache"].map(|name| {
        artifacts
            .path(name)
            .to_str()
            .expect("a UTF-8 path")
            .to_owned()
    });
    let data = repository_data();
    let data = data.to_str().expect("a UTF-8 path");
    let mut p = CsPolicy::start_with(
        artifacts,
        &launcher,
        "source = \"policy\"\n",
        &[
            "--state-dir",
            &state,
            "--cache-dir",
            &cache,
            "--data-dir",
            data,
        ],
        |_| {},
    );
    let source = p.s.artifacts.path("config/policy/Default.cs");
    assert_eq!(
        fs::read_to_string(&source).expect("the default policy copied"),
        fs::read_to_string(repository_data().join("skel/policy/Default.cs")).expect("the skel's"),
    );
    p.wait_for_host_line("the copied default policy's trial", 1, |l| {
        l.contains(ON_TRIAL)
    });
    p.wait_for_status("the default policy on trial", |status| {
        status.contains("\"on_trial\": true")
    });
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));

    let edited = fs::read_to_string(&source)
        .expect("the copy")
        .replace(DEFAULT_PLACEMENT, ".Place(Placement.At(300, 200))");
    assert!(
        edited.contains("Placement.At"),
        "the skel's placement is {DEFAULT_PLACEMENT}"
    );
    fs::write(&source, edited).expect("the edit");
    p.wait_for_host_line("the edited policy's trial", 2, |l| l.contains(ON_TRIAL));
    let b = p.c.map(WINDOW);
    p.expect_corner(b, (300.0, 200.0));

    fs::write(&source, "this is no C#").expect("a broken save");
    p.wait_for_status("the save that does not compile", |status| {
        status.contains("does not compile")
    });
    let c = p.c.map(WINDOW);
    p.expect_corner(c, (300.0, 200.0));
    assert_eq!(p.missed(), 0, "every request was answered in time");
    p.s.close_from_host();
    // The session (sway, its sandbox and the e2e lock) ends before the next starts.
    drop(p);

    let artifacts = Artifacts::new("nested_policy_hot_reload-without-places");
    let mut p = CsPolicy::start_with(artifacts, &launcher, "", &[], |sway| {
        let elsewhere = sway.dir(SandboxDir::Config).join("kokewm/policy");
        fs::create_dir_all(&elsewhere).expect("a policy under XDG_CONFIG_HOME");
        let default = fs::read_to_string(repository_data().join("skel/policy/Default.cs"))
            .expect("the skel's default policy")
            .replace(DEFAULT_PLACEMENT, ".Place(Placement.At(500, 400))");
        fs::write(elsewhere.join("Default.cs"), default).expect("the policy");
    });
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    p.wait_for_status("the built-in policy's status", |status| {
        status.contains("\"policy\": \"builtin\"")
    });
    assert_eq!(
        p.host_count(|l| l.contains("are not all set")),
        1,
        "{}",
        p.host_tail()
    );
    assert_eq!(
        p.host_count(|l| l.contains(ON_TRIAL)),
        0,
        "{}",
        p.host_tail()
    );
    for dir in [SandboxDir::State, SandboxDir::Cache] {
        let made = p.s.sway.dir(dir).join("kokewm");
        assert!(!made.exists(), "the host wrote {}", made.display());
    }
    assert!(
        !p.s.artifacts.path("config/policy").exists(),
        "nothing is copied without a state directory"
    );
    p.s.close_from_host();
}

/// The skel's workspace keys, as `Default.cs` declares them.
const SKEL_WORKSPACES: &str = "switchWith: \"Ctrl+Mod\"";

/// ADR-022 decision 15, m4-plan V8 (`nested_policy_reset_bundle`): a hot reload of the
/// source's policy starts a generation of the host's in the same connection, which opens with
/// `ResetDeclarations` and its declarations in one batch. The default policy (welcomed in the
/// eighth stage: kokeWM and the shipped host both speak [2, 8]) has a window on each
/// of its first two groups, the second shown; edited to switch its workspaces with Alt+Super
/// instead of Ctrl+Super, its new generation declares its bindings again (one
/// more declaration, as many bindings, none refused). Kokewm kept the groups through the
/// Reset: the first group's window stays hidden and the second's shown. The old keys are no
/// binding any more (the focused client gets Ctrl+Super+Left), the new keys switch to the
/// first group and back.
#[test]
fn nested_policy_reset_bundle() {
    let launcher = host_dll(LAUNCHER_VAR);
    let artifacts = Artifacts::new("nested_policy_reset_bundle");
    let [state, cache] = ["state", "cache"].map(|name| {
        artifacts
            .path(name)
            .to_str()
            .expect("a UTF-8 path")
            .to_owned()
    });
    let data = repository_data();
    let data = data.to_str().expect("a UTF-8 path");
    let mut p = CsPolicy::start_with(
        artifacts,
        &launcher,
        "source = \"policy\"\n",
        &[
            "--state-dir",
            &state,
            "--cache-dir",
            &cache,
            "--data-dir",
            data,
        ],
        |_| {},
    );
    p.wait_for_host_line("the copied default policy's trial", 1, |l| {
        l.contains(ON_TRIAL)
    });
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=8")),
        1
    );
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    p.switch_workspace(KEY_RIGHT);
    p.c.until("the second group shows", |c| !shown(c, a));
    let b = p.c.map(WINDOW);
    p.expect_corner(b, (0.0, 0.0));
    let declared = p.count(|l| l.contains(DECLARED));

    let source = p.s.artifacts.path("config/policy/Default.cs");
    let edited = fs::read_to_string(&source)
        .expect("the copy")
        .replace(SKEL_WORKSPACES, "switchWith: \"Alt+Mod\"");
    assert!(
        edited.contains("\"Alt+Mod\""),
        "the skel's workspace keys are {SKEL_WORKSPACES}"
    );
    fs::write(&source, edited).expect("the edit");
    p.wait_for_host_line("the edited policy's trial", 2, |l| l.contains(ON_TRIAL));
    p.wait_for("the new generation's bindings", declared + 1, |l| {
        l.contains(DECLARED)
    });
    let counts: Vec<String> =
        p.s.kokewm
            .log()
            .lines()
            .filter(|l| l.contains(DECLARED))
            .map(|l| {
                l.split_whitespace()
                    .filter(|w| w.starts_with("count=") || w.starts_with("refused="))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
    let [before, after] = &counts[declared - 1..=declared] else {
        unreachable!("two declarations");
    };
    assert_eq!(
        after, before,
        "the new generation declares as many bindings: {counts:?}"
    );
    assert!(after.ends_with(" refused=0"), "{counts:?}");
    assert_eq!(
        p.count(|l| l.contains(HELLO)),
        1,
        "the same connection: no new hello"
    );
    p.c.until("the groups stay through the Reset", |c| {
        !shown(c, a) && shown(c, b)
    });

    let keys = p.c.client().keys().len();
    p.switch_workspace(KEY_LEFT);
    p.c.until("the old keys reach the focused client", |c| {
        c.keys()[keys..].contains(&(KEY_LEFT, true))
    });
    assert!(
        shown(p.c.client(), b) && !shown(p.c.client(), a),
        "the old keys switch nothing"
    );
    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTALT, KEY_LEFTMETA, KEY_LEFT])
        .expect("Alt+Super+Left");
    p.c.until("the new keys show the first group", |c| {
        shown(c, a) && !shown(c, b)
    });
    p.s.sway
        .input()
        .key_combo(&[KEY_LEFTALT, KEY_LEFTMETA, KEY_RIGHT])
        .expect("Alt+Super+Right");
    p.c.until("and the second again", |c| !shown(c, a) && shown(c, b));
    assert_eq!(p.missed(), 0, "every request was answered in time");
    p.s.close_from_host();
}

/// The UI sample's colour that its hot reload changes (`policy/samples/ui-decoration`), and
/// the glass sample's (`policy/samples/ui-decoration-glass`).
const SAMPLE_ACTIVE: &str = "\"#222222AA\"";
const GLASS_TINT: &str = "\"#3A6EA555\"";
/// The files of those samples under `policy/samples/`, which their sessions copy.
const UI_SAMPLE: &str = "ui-decoration/UiDecoration.cs";
const GLASS_SAMPLE: &str = "ui-decoration-glass/UiDecorationGlass.cs";
/// kokewm's log filter of the UI sample's e2e: the info lines the e2e reads, and the policy
/// link's debug lines, which say when a batch of the policy changed its UI.
const UI_LOG: &str = "info,kokewm_core::app::policy=debug";
/// What kokewm logs (debug) when a batch of the policy changed the UI it declares.
pub(crate) const UI_CHANGED: &str = "the policy's UI changed";
/// What kokewm logs (debug) of a policy command it refuses whole.
const COMMAND_REFUSED: &str = "refusing a policy command";
/// What the host logs when its Welcome announced the nodes of a slot kokeWM takes
/// (`Welcome.ui_limits`: koke-policy's `ui::limits::MAX_NODES`, 4096).
const UI_CAPS: &str = "kokeWM takes 4096 nodes a slot";
/// What the SDK logs when kokeWM refused a decoration's declaration (`DeclarationsRefused`),
/// when a decoration cannot be declared or patched, and when the session's stage has no UI.
const UI_NOT_DECLARED: [&str; 4] = [
    "kokeWM refused its declaration",
    "cannot be declared",
    "it keeps the slot's",
    "they are not declared",
];

/// m6-plan K4 (`nested_policy_ui_sample`, PR-29): the runnable UI sample
/// (`policy/samples/ui-decoration`) as a user's `[policy] source`: the launcher compiles it
/// against the SDK alone and runs it on trial (it places the first window as the default
/// policy does), and a save of it (another colour of its decoration) compiles and runs as the
/// next generation on the same connection, which goes on answering in time. kokeWM chooses
/// stage 3 (M6's K2) and its Welcome announces the nodes of a slot it takes, which the host
/// reads; the sample's two decorations reach kokeWM's declaration set (its UI changes, and
/// neither kokeWM nor the SDK refuses a declaration), and the next generation declares them
/// again, in another colour, in its Reset's batch (its UI changes again). What the sample
/// declares is the C# tests' (`UiSampleTests`); what kokeWM draws of it is U5's, and the
/// rebuild of a window whose title changes is [`nested_policy_ui_rebuild_title`]'s.
#[test]
fn nested_policy_ui_sample() {
    ui_sample_session(
        "nested_policy_ui_sample",
        UI_SAMPLE,
        SAMPLE_ACTIVE,
        "\"#112233AA\"",
    );
}

/// m6-plan K6: the glass sample (`policy/samples/ui-decoration-glass`) as a user's
/// `[policy] source`, as [`nested_policy_ui_sample`] runs the UI sample: the launcher compiles
/// it against the SDK and the default package, and kokeWM takes its glass (a backdrop under the
/// client, gradients, shadows, springs, a binding of the pointer, insets by the window's state)
/// and the default package's decoration after it, then both again from a save in another tint.
/// What it declares is the C# tests' (`UiGlassSampleTests`); what kokeWM draws of it is U5's,
/// U8's and s11-glass's.
#[test]
fn nested_policy_ui_glass_sample() {
    ui_sample_session(
        "nested_policy_ui_glass_sample",
        GLASS_SAMPLE,
        GLASS_TINT,
        "\"#20508055\"",
    );
}

/// The samples the two sessions above copy are the tree's (checked without a session, so that
/// `scripts/check.sh` runs it).
#[test]
fn the_ui_samples_the_sessions_copy_are_the_trees() {
    for sample in [UI_SAMPLE, GLASS_SAMPLE] {
        let file = sample_file(sample);
        assert!(file.is_file(), "the sample {}", file.display());
    }
}

/// A sample's file (`policy/samples/<sample>`).
fn sample_file(sample: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../policy/samples")
        .join(sample)
}

/// The session of a UI sample (`policy/samples/<sample>`) as a user's `[policy] source`, whose
/// save replaces `colour` with `edited` (see [`nested_policy_ui_sample`]).
fn ui_sample_session(name: &str, sample: &str, colour: &str, edited: &str) {
    let launcher = host_dll(LAUNCHER_VAR);
    let artifacts = Artifacts::new(name);
    let sample = sample_file(sample);
    let file = sample.file_name().expect("the sample's file name");
    let policy = artifacts.path("config/policy");
    fs::create_dir_all(&policy).expect("the configuration's policy directory");
    fs::copy(&sample, policy.join(file)).expect("the sample");
    let [state, cache] = ["state", "cache"].map(|name| {
        artifacts
            .path(name)
            .to_str()
            .expect("a UTF-8 path")
            .to_owned()
    });
    let data = repository_data();
    let data = data.to_str().expect("a UTF-8 path");
    let args = [
        "--state-dir",
        &state,
        "--cache-dir",
        &cache,
        "--data-dir",
        data,
    ];
    let setup = CsSetup {
        dll: launcher,
        policy: "source = \"policy\"\n",
        args: &args,
        launch: Launch {
            log: Some(UI_LOG),
            ..Launch::default()
        },
        ..CsSetup::default_host()
    };
    let mut p = CsPolicy::start_set_up(artifacts, &setup, |_| {});
    let source = p.s.artifacts.path("config/policy").join(file);
    assert!(
        !p.s.artifacts.path("config/policy/Default.cs").exists(),
        "the skel's policy is not copied over the sample"
    );
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=8")),
        1,
        "kokeWM chose stage 8"
    );
    p.wait_for_host_line("the nodes of a slot Welcome announced", 1, |l| {
        l.contains(UI_CAPS)
    });
    p.wait_for_host_line("the sample's trial", 1, |l| l.contains(ON_TRIAL));
    p.wait_for_status("the sample on trial", |status| {
        status.contains("\"on_trial\": true")
    });
    p.wait_for("the sample's decorations declared", 1, |l| {
        l.contains(UI_CHANGED)
    });
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    let declared = p.count(|l| l.contains(UI_CHANGED));

    let text = fs::read_to_string(&source)
        .expect("the copy")
        .replace(colour, edited);
    assert!(text.contains(edited), "the sample's colour is {colour}");
    fs::write(&source, text).expect("the edit");
    p.wait_for_host_line("the edited sample's trial", 2, |l| l.contains(ON_TRIAL));
    p.wait_for(
        "the edited sample's decorations declared",
        declared + 1,
        |l| l.contains(UI_CHANGED),
    );
    let b = p.c.map(WINDOW);
    p.c.until("the next generation places the next window", |c| {
        shown(c, b)
    });
    assert_eq!(
        p.count(|l| l.contains(HELLO)),
        1,
        "the same connection: no new hello"
    );
    assert_eq!(
        p.host_count(|l| l.contains(UI_CAPS)),
        1,
        "one Welcome: {}",
        p.host_tail()
    );
    expect_ui_taken(&p);
    assert_eq!(p.missed(), 0, "every request was answered in time");
    p.s.close_from_host();
}

/// m6-plan K6: the default host (the built-in default policy) on kokeWM's stage 3 declares
/// the default package's decoration, which kokeWM takes as it is (its UI changes once, and
/// neither kokeWM nor the SDK refuses it), and goes on placing windows. That the declaration is
/// the default package's, byte for byte the wire fixture `ui-declare-default`, is the C# tests'
/// (`DefaultPackageTests`).
#[test]
fn nested_policy_ui_default_package() {
    let setup = CsSetup {
        launch: Launch {
            log: Some(UI_LOG),
            ..Launch::default()
        },
        ..CsSetup::default_host()
    };
    let mut p = CsPolicy::start_set_up(
        Artifacts::new("nested_policy_ui_default_package"),
        &setup,
        |_| {},
    );
    assert_eq!(
        p.count(|l| l.contains(HELLO) && l.contains(" version=8")),
        1,
        "kokeWM chose stage 8"
    );
    p.wait_for("the default package's decoration declared", 1, |l| {
        l.contains(UI_CHANGED)
    });
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));
    assert_eq!(
        p.count(|l| l.contains(UI_CHANGED)),
        1,
        "one declaration of the UI"
    );
    expect_ui_taken(&p);
    assert_eq!(p.missed(), 0, "every request was answered in time");
    p.s.close_from_host();
}

/// The skel's default policy's decoration, as `Default.cs` declares it from stage 3.
const SKEL_DECORATE: &str = "policy.Decorate(new DefaultDecoration());";

/// What kokewm logs (info) of each batch of the host's that holds a `ResetDeclarations`, with
/// the resets so far (`resets=N`).
const RESET: &str = "the policy host reset its declarations";

impl CsPolicy {
    /// Waits until the host ran its `n`th generation on trial (the line `generation G (…) runs,
    /// on trial`) and kokewm took that generation's opening batch (its Reset is the G + 1th:
    /// every generation from the first, the built-in's, opens with one), and returns G + 1.
    pub(crate) fn reloaded(&self, what: &str, n: usize) -> usize {
        self.wait_for_host_line(what, n, |l| l.contains(ON_TRIAL));
        let output = fs::read_to_string(&self.host_log).unwrap_or_default();
        let line = output
            .lines()
            .filter(|l| l.contains(ON_TRIAL))
            .nth(n - 1)
            .expect("the trial's line");
        let generation: usize = line
            .split_once("generation ")
            .and_then(|(_, rest)| rest.split_whitespace().next())
            .and_then(|g| g.parse().ok())
            .unwrap_or_else(|| panic!("no generation in {line:?}"));
        let resets = format!(" resets={}", generation + 1);
        self.wait_for(&format!("{what}: its opening batch"), 1, |l| {
            l.contains(RESET) && l.contains(&resets)
        });
        generation + 1
    }
}

/// m6-plan K5 (`nested_policy_ui_hot_reload`; ADR-022 decision 15, m6-plan 3.45 and K4's
/// whole redeclaration): the hot reload of a policy's UI (the third stage's part of the
/// contract; the skel's default policy is welcomed in the fourth since M7, whose declarations
/// its batches also hold). The skel's default policy,
/// copied as a source, declares the default package's decoration; each generation (the
/// built-in one the launcher serves first too) opens with one batch on the same connection,
/// `ResetDeclarations` and its declarations, so that kokeWM's UI changes once a batch, never to
/// its own between the Reset and the declaration (the changes are as many as the Resets): a
/// save that places windows elsewhere declares the decoration again in its batch, a save that
/// does not compile changes nothing (the UI and the placement stay), and a save that declares
/// no decoration leaves kokeWM's own. kokeWM refuses nothing, and the host answers every
/// request in time.
#[test]
fn nested_policy_ui_hot_reload() {
    let launcher = host_dll(LAUNCHER_VAR);
    let artifacts = Artifacts::new("nested_policy_ui_hot_reload");
    let [state, cache] = ["state", "cache"].map(|name| {
        artifacts
            .path(name)
            .to_str()
            .expect("a UTF-8 path")
            .to_owned()
    });
    let data = repository_data();
    let data = data.to_str().expect("a UTF-8 path");
    let args = [
        "--state-dir",
        &state,
        "--cache-dir",
        &cache,
        "--data-dir",
        data,
    ];
    let setup = CsSetup {
        dll: launcher,
        policy: "source = \"policy\"\n",
        args: &args,
        launch: Launch {
            log: Some(UI_LOG),
            ..Launch::default()
        },
        ..CsSetup::default_host()
    };
    let mut p = CsPolicy::start_set_up(artifacts, &setup, |_| {});
    let source = p.s.artifacts.path("config/policy/Default.cs");
    // The bindings are the last that a batch says: its change of the UI is in the log by then.
    let changes = |p: &CsPolicy, batches| {
        p.wait_for("the batches' bindings", batches, |l| l.contains(DECLARED));
        p.count(|l| l.contains(UI_CHANGED))
    };
    let batches = p.reloaded("the copied default policy's trial", 1);
    assert_eq!(
        changes(&p, batches),
        batches,
        "one change of the UI a generation's batch"
    );
    let a = p.c.map(WINDOW);
    p.expect_corner(a, (0.0, 0.0));

    let copied = fs::read_to_string(&source).expect("the copy");
    assert!(
        copied.contains(DEFAULT_PLACEMENT) && copied.contains(SKEL_DECORATE),
        "the skel's policy is as this test edits it"
    );
    fs::write(
        &source,
        copied.replace(DEFAULT_PLACEMENT, ".Place(Placement.At(300, 200))"),
    )
    .expect("the edit");
    let batches = p.reloaded("the edited policy's trial", 2);
    assert_eq!(
        changes(&p, batches),
        batches,
        "one change a reload: the Reset and the declaration in one batch"
    );
    let b = p.c.map(WINDOW);
    p.expect_corner(b, (300.0, 200.0));

    fs::write(&source, "this is no C#").expect("a broken save");
    p.wait_for_status("the save that does not compile", |status| {
        status.contains("does not compile")
    });
    let c = p.c.map(WINDOW);
    p.expect_corner(c, (300.0, 200.0));
    assert_eq!(
        changes(&p, batches),
        batches,
        "a save that does not compile changes nothing"
    );
    assert_eq!(p.count(|l| l.contains(RESET)), batches, "nor declares");

    fs::write(
        &source,
        copied
            .replace(DEFAULT_PLACEMENT, ".Place(Placement.At(300, 200))")
            .replace(SKEL_DECORATE, "_ = policy;"),
    )
    .expect("a save without decorations");
    let batches = p.reloaded("the undecorated policy's trial", 3);
    assert_eq!(
        changes(&p, batches),
        batches,
        "kokeWM's own UI, in the one batch"
    );
    let d = p.c.map(WINDOW);
    p.c.until("the undecorated generation places the next window", |c| {
        shown(c, d)
    });
    assert_eq!(
        p.count(|l| l.contains(HELLO)),
        1,
        "the same connection: no new hello"
    );
    expect_ui_taken(&p);
    assert_eq!(p.missed(), 0, "every request was answered in time");
    p.s.close_from_host();
}

/// Neither kokewm nor the SDK refused a command or a declaration of the policy's.
pub(crate) fn expect_ui_taken(p: &CsPolicy) {
    let refused: Vec<String> =
        p.s.kokewm
            .log()
            .lines()
            .filter(|l| l.contains(COMMAND_REFUSED))
            .map(str::to_owned)
            .collect();
    assert!(refused.is_empty(), "kokewm refused commands: {refused:#?}");
    assert_eq!(
        p.host_count(|l| UI_NOT_DECLARED.iter().any(|said| l.contains(said))),
        0,
        "every declaration is taken: {}",
        p.host_tail()
    );
}

// --- m6-plan U5's wiring (wave 3b): the rebuilds and the motion of a live window. ---

/// kokewm's log filter of the decorations' e2e: [`UI_LOG`] and the decorations' own debug
/// lines (`kokewm_core::app::ui`).
pub(crate) const UI_DRIVE_LOG: &str =
    "info,kokewm_core::app::policy=debug,kokewm_core::app::ui=debug";
/// What kokewm logs (debug) when it asks the host for a window's rebuild (`Event.ui_state`).
pub(crate) const REBUILD_ASKED: &str = "kokeWM asks the policy to rebuild a window's decoration";
/// What kokewm logs (debug) when a batch's window patches answered rebuild notices.
pub(crate) const REBUILD_ANSWERED: &str = "the policy answered UI notices";
/// What kokewm logs (debug) of a window's patch it dropped (stale or unknown).
const PATCH_DROPPED: &str = "dropping a window's UI patch";
/// What kokewm logs (debug) when a window's decoration starts to move to a new revision.
pub(crate) const DECORATION_MOVES: &str = "a window's decoration moves to its new revision";
/// The UI sample's app id whose decoration reads the title (`Flagged`), its base colour, and
/// what its opacity reads (the focus alone: a save that reads `urgent` too has another state
/// space, which the SDK declares anew rather than patches).
pub(crate) const FLAGGED_APP: &str = "kokewm-ui-sample";
const FLAGGED_BASE: &str = "\"#1E1E2EEE\"";
const FLAGGED_OPACITY: &str = "Opacity = s.Focused ? 1 : 0.85f,";

/// The UI sample (`policy/samples/ui-decoration`) as a user's `[policy] source`, its
/// decorations declared, with kokewm logging [`UI_DRIVE_LOG`]: the session and the sample's
/// copy kokewm's launcher builds.
fn ui_sample_started(name: &str) -> (CsPolicy, PathBuf) {
    let launcher = host_dll(LAUNCHER_VAR);
    let artifacts = Artifacts::new(name);
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../policy/samples/ui-decoration/UiDecoration.cs");
    let policy = artifacts.path("config/policy");
    fs::create_dir_all(&policy).expect("the configuration's policy directory");
    let source = policy.join("UiDecoration.cs");
    fs::copy(&sample, &source).expect("the sample");
    let [state, cache] = ["state", "cache"].map(|name| {
        artifacts
            .path(name)
            .to_str()
            .expect("a UTF-8 path")
            .to_owned()
    });
    let data = repository_data();
    let data = data.to_str().expect("a UTF-8 path");
    let args = [
        "--state-dir",
        &state,
        "--cache-dir",
        &cache,
        "--data-dir",
        data,
    ];
    let setup = CsSetup {
        dll: launcher,
        policy: "source = \"policy\"\n",
        args: &args,
        launch: Launch {
            log: Some(UI_DRIVE_LOG),
            ..Launch::default()
        },
        ..CsSetup::default_host()
    };
    let p = CsPolicy::start_set_up(artifacts, &setup, |_| {});
    p.wait_for_host_line("the sample's trial", 1, |l| l.contains(ON_TRIAL));
    p.wait_for("the sample's decorations declared", 1, |l| {
        l.contains(UI_CHANGED)
    });
    (p, source)
}

/// Maps a window of the sample's flagged decoration (its app id), titled `title`, that asks
/// for server-side decorations.
fn map_flagged(p: &mut CsPolicy, title: &str) -> ClientToplevel {
    p.c.map_with(WINDOW, |client, toplevel| {
        client.set_app_id(toplevel, FLAGGED_APP).expect("an app id");
        client.set_title(toplevel, title).expect("a title");
        client
            .decorate(
                toplevel,
                Some(kokewm_core::testkit::client::DecorationMode::Server),
            )
            .expect("kokewm offers xdg-decoration");
    })
}

/// m6-plan U5 (J-4033, J-4044 (5)): a window of the UI sample's decoration that reads the
/// title: kokeWM asks the host for its rebuild when the window takes the slot and again
/// when its title changes, after the world that carries the title; the host's `Build` of
/// the new title answers with the window's patch, which kokeWM takes (no patch dropped, no
/// declaration refused), and the host answers every request in time. The titles' fonts are
/// the bundled test fonts alone (J-4319).
#[test]
fn nested_policy_ui_rebuild_title() {
    let (mut p, _source) = ui_sample_started("nested_policy_ui_rebuild_title");
    let window = map_flagged(&mut p, "plain");
    p.wait_for("the first rebuild asked", 1, |l| l.contains(REBUILD_ASKED));
    p.wait_for("the first rebuild answered", 1, |l| {
        l.contains(REBUILD_ANSWERED)
    });
    p.c.client()
        .set_title(window, "[!] flagged")
        .expect("a new title");
    p.c.client().commit(window).expect("a commit");
    p.c.until("kokewm has the title", |_| true);
    p.wait_for("the title's rebuild asked", 2, |l| {
        l.contains(REBUILD_ASKED)
    });
    p.wait_for("the title's rebuild answered", 2, |l| {
        l.contains(REBUILD_ANSWERED)
    });
    assert_eq!(
        p.count(|l| l.contains(PATCH_DROPPED)),
        0,
        "every answer was taken"
    );
    expect_ui_taken(&p);
    assert_eq!(p.missed(), 0, "every request was answered in time");
    // The titles are of the bundled test fonts alone (`--font-dir`; J-4319): their five
    // faces (the fifth Noto Color Emoji's two glyphs, C-18), not the system's.
    p.wait_for("the bundled test fonts loaded", 1, |l| {
        l.contains("fonts loaded") && l.contains("faces=5")
    });
    assert_eq!(
        p.count(|l| l.contains("fonts loaded") && !l.contains("faces=5")),
        0,
        "no other fonts"
    );
    p.s.close_from_host();
}

/// m6-plan U5 (C-50's redeclaration, J-4044 (5)): a save of the sample that reads another
/// atom (another state space) in another base colour, while a window shows its flagged
/// decoration, comes as the next generation's redeclaration of the same slot; the window
/// is asked for its rebuild again, and its decoration moves to the new one (its spring, not
/// a jump), the nodes of the same ids moving on; the host answers every request in time and
/// no declaration is refused. G2-09's row (cp-m6-3-review; J-4542): `kokectl debug ui` shows
/// the window decorated all along, at revisions that never go back, and at a later one once
/// its decoration moves on. A look that lands between the redeclaration and the rebuild's
/// answer must show the earlier revision, but whether one lands there is luck (`held` in
/// `revisions.txt`): that the earlier revision is held until the answer is the L2's
/// (`app::ui::drive::tests::a_redeclaration_holds_the_earlier_revision_until_the_answer_and_moves_on`).
#[test]
fn nested_policy_ui_redeclare_springs_on() {
    let (mut p, source) = ui_sample_started("nested_policy_ui_redeclare_springs_on");
    let _window = map_flagged(&mut p, "plain");
    p.wait_for("the first rebuild answered", 1, |l| {
        l.contains(REBUILD_ANSWERED)
    });
    let ipc = crate::shell_ipc::Ipc::of(p.s.sway.runtime_dir(), &p.s.kokewm);
    let before = redeclared_revision(&ipc).expect("the window's revision before the save");
    let declared = p.count(|l| l.contains(UI_CHANGED));
    let moved = p.count(|l| l.contains(DECORATION_MOVES));
    let asked = p.count(|l| l.contains(REBUILD_ASKED));
    let answered = p.count(|l| l.contains(REBUILD_ANSWERED));
    let text = fs::read_to_string(&source).expect("the copy");
    assert!(
        text.contains(FLAGGED_BASE) && text.contains(FLAGGED_OPACITY),
        "the sample's flagged decoration is as this test edits it"
    );
    let text = text.replace(FLAGGED_BASE, "\"#2E1E3EEE\"").replace(
        FLAGGED_OPACITY,
        "Opacity = s.Focused && !s.Urgent ? 1 : 0.85f,",
    );
    fs::write(&source, text).expect("the edit");
    let mut held = 0;
    let mut revisions = vec![before];
    let moved_on = poll(HOST_TIMEOUT, POLL, || {
        // kokewm logs (on its unbuffered stderr) in the loop that serves the IPC: a revision
        // read after the redeclaration and before the answer's line is the held one.
        let redeclared = p.count(|l| l.contains(UI_CHANGED)) > declared;
        let revision = redeclared_revision(&ipc).expect("the window decorated all along");
        let unanswered = p.count(|l| l.contains(REBUILD_ANSWERED)) == answered;
        if redeclared && unanswered {
            assert_eq!(revision, before, "the earlier revision until the answer");
            held += 1;
        }
        revisions.push(revision);
        (p.count(|l| l.contains(DECORATION_MOVES)) > moved).then_some(())
    });
    assert!(
        moved_on.is_some(),
        "the window's decoration does not move on"
    );
    let after = poll(HOST_TIMEOUT, POLL, || {
        redeclared_revision(&ipc).filter(|&r| r > before)
    });
    assert!(
        after.is_some(),
        "a later revision after the answer: {revisions:?}"
    );
    assert!(
        revisions.windows(2).all(|w| w[0] <= w[1]),
        "the revisions never go back: {revisions:?}"
    );
    p.s.artifacts.write(
        "revisions.txt",
        format!("{held} looks held the earlier revision; seen {revisions:?}\n"),
    );
    p.wait_for_host_line("the edited sample's trial", 2, |l| l.contains(ON_TRIAL));
    p.wait_for(
        "the edited sample's decorations declared",
        declared + 1,
        |l| l.contains(UI_CHANGED),
    );
    p.wait_for("the window asked for its rebuild again", asked + 1, |l| {
        l.contains(REBUILD_ASKED)
    });
    p.wait_for("the window's decoration moves on", moved + 1, |l| {
        l.contains(DECORATION_MOVES)
    });
    expect_ui_taken(&p);
    assert_eq!(p.missed(), 0, "every request was answered in time");
    p.s.close_from_host();
}

/// The revision `kokectl debug ui` shows of the window of the sample's flagged decoration, if
/// it shows a decoration's revision.
fn redeclared_revision(ipc: &crate::shell_ipc::Ipc) -> Option<u64> {
    ipc.ui_of(FLAGGED_APP)
        .filter(|w| w.shows == "decorated")
        .and_then(|w| w.revision)
}

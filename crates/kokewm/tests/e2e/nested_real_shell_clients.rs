// SPDX-License-Identifier: GPL-3.0-or-later
//! The real shell clients' smoke (m6-plan 3 の 47, 6.1's `#[ignore]` list, 付録 C の C-29; F2):
//! waybar, wofi, wlr-randr, wdisplays, kanshi and fcitx5, each started in turn against the
//! nested kokewm's own socket, in the session's sandbox (HOME, every XDG base directory and
//! both buses under `target/`; the session bus is the sandbox's own `dbus-daemon`), with its
//! configuration in the sandbox's `XDG_CONFIG_HOME`. kokewm runs the C# default host (its
//! workspaces) and a test client's window. Each client is judged by its own protocol traffic
//! (`WAYLAND_DEBUG=1`, [`ClientWire`]): what it bound and what kokeWM told it.
//!
//! - wlr-randr lists the heads (output-management v4) and exits 0.
//! - kanshi applies a profile that matches every output (`output * enable`), and kokeWM answers
//!   it `failed`, as the nested backend answers every apply (it changes no output: m6-plan
//!   C-10's `nested_output_management_lists_heads_and_fails_apply`); a profile that applies is
//!   S11's, on the TTY.
//! - waybar shows a bar of `ext/workspaces` and `wlr/taskbar` (a layer surface drawn: its
//!   configure acknowledged and a buffer committed on its own surface; the policy's workspaces
//!   named, the window's handle with its app id).
//! - wofi's dmenu opens as a layer surface, drawn as waybar's, and takes the keyboard.
//! - wdisplays starts and shows its window (an xdg toplevel drawn as waybar's surface) and its
//!   list of the heads (no xdotool: what it lists is its traffic, the heads' names and the
//!   manager's `done`).
//! - fcitx5 binds foreign-toplevel and is told of the switch of the active window from one
//!   application to another (its per-application state's input).
//!
//! A client that was configured and stalls before it draws, but stays alive, fails: what is
//! drawn is read of its traffic ([`ClientWire::presented_layer_surface`],
//! [`ClientWire::presented_xdg_toplevel`]). A client that stays and, within [`GRACE`] after
//! its traffic passed, ends or receives a protocol error fails too ([`harmed`]).
//!
//! A client whose program is not installed fails the smoke, unless the run names it in
//! `KOKEWM_REAL_CLIENTS_SKIP` (programs separated by commas): then it is skipped, and said so
//! in `summary.txt` (the wave 4b audit: a run with none installed passed). The
//! summary holds names, outcomes and counts only: the traffic itself, which holds the windows'
//! titles, stays in the artifacts.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::process::CommandExt as _;
use std::process::{Child, Stdio};
use std::time::Duration;

use kokewm_core::testkit::client::ClientToplevel;
use kokewm_core::testkit::sandbox::SandboxDir;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::client_wire::ClientWire;
use crate::deadline::poll;
use crate::nested_policy::{CsPolicy, WINDOW};

/// How long a client may take to do what it is judged by, and to end once asked to.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(30);
const END_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a client that stays must go on unharmed once its traffic passed ([`harmed`]).
const GRACE: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(100);
/// How many workspaces the default policy declares for each monitor.
const WORKSPACES: usize = 12;
/// The test client's windows: the first is mapped before every client, the second during
/// fcitx5's turn (the switch of the active application).
const APPS: [&str; 2] = ["kokewm-real-a", "kokewm-real-b"];

/// waybar's bar: the policy's workspaces and the taskbar, and nothing that reads the system.
const WAYBAR_CONFIG: &str = r#"{
  "layer": "top",
  "position": "top",
  "height": 26,
  "modules-left": ["ext/workspaces", "wlr/taskbar"],
  "modules-center": [],
  "modules-right": [],
  "ext/workspaces": { "format": "{name}" },
  "wlr/taskbar": { "format": "{app_id}" }
}
"#;
const WAYBAR_STYLE: &str = "* { font-size: 12px; }\n";
/// kanshi's profile: every output enabled as it is.
const KANSHI_CONFIG: &str = "profile f2 {\n\toutput * enable\n}\n";
/// wofi's dmenu entries.
const WOFI_ENTRIES: &str = "one\ntwo\n";

/// How a client runs.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Runs {
    /// It ends by itself, with 0, and its standard output has a line.
    Once,
    /// It stays until it is ended.
    Stays,
}

/// A real client of the smoke.
struct RealClient {
    /// Its program (and name).
    program: &'static str,
    args: &'static [&'static str],
    runs: Runs,
    /// Files it reads, under the sandbox's `XDG_CONFIG_HOME`.
    config: &'static [(&'static str, &'static str)],
    /// What its standard input gives.
    input: Option<&'static str>,
    /// The interfaces its summary counts.
    interfaces: &'static [&'static str],
    /// Whether the window of the second application is mapped once it bound what it needs.
    switches: bool,
    /// What its traffic must show: `None` once it does, else what is missing.
    judge: fn(&ClientWire) -> Option<String>,
}

const OUTPUT_MANAGEMENT: [&str; 3] = [
    "zwlr_output_manager_v1",
    "zwlr_output_head_v1",
    "zwlr_output_configuration_v1",
];
const LAYER: [&str; 3] = [
    "zwlr_layer_shell_v1",
    "zwlr_layer_surface_v1",
    "wl_keyboard",
];
const WAYBAR: [&str; 6] = [
    "zwlr_layer_shell_v1",
    "zwlr_layer_surface_v1",
    "zwlr_foreign_toplevel_manager_v1",
    "zwlr_foreign_toplevel_handle_v1",
    "ext_workspace_manager_v1",
    "ext_workspace_handle_v1",
];
/// A foreign-toplevel handle's `state` with no state in it (so not `activated`).
const NO_STATE: &str = "array[0]";
const FOREIGN_TOPLEVEL: [&str; 2] = [
    "zwlr_foreign_toplevel_manager_v1",
    "zwlr_foreign_toplevel_handle_v1",
];

const CLIENTS: [RealClient; 6] = [
    RealClient {
        program: "wlr-randr",
        args: &[],
        runs: Runs::Once,
        config: &[],
        input: None,
        interfaces: &OUTPUT_MANAGEMENT,
        switches: false,
        judge: |w| {
            missing(&[
                (
                    "the output manager bound",
                    w.bound("zwlr_output_manager_v1").is_some(),
                ),
                (
                    "a head named",
                    w.events("zwlr_output_head_v1", "name").count() >= 1,
                ),
                (
                    "the manager's done",
                    w.events("zwlr_output_manager_v1", "done").count() >= 1,
                ),
            ])
        },
    },
    RealClient {
        program: "kanshi",
        args: &[],
        runs: Runs::Stays,
        config: &[("kanshi/config", KANSHI_CONFIG)],
        input: None,
        interfaces: &OUTPUT_MANAGEMENT,
        switches: false,
        judge: |w| {
            missing(&[
                (
                    "the output manager bound",
                    w.bound("zwlr_output_manager_v1").is_some(),
                ),
                (
                    "a configuration applied",
                    w.requests("zwlr_output_configuration_v1", "apply") >= 1,
                ),
                (
                    "the nested backend's refusal",
                    w.events("zwlr_output_configuration_v1", "failed").count() >= 1,
                ),
            ])
        },
    },
    RealClient {
        program: "waybar",
        args: &[],
        runs: Runs::Stays,
        config: &[
            ("waybar/config", WAYBAR_CONFIG),
            ("waybar/style.css", WAYBAR_STYLE),
        ],
        input: None,
        interfaces: &WAYBAR,
        switches: false,
        judge: |w| {
            missing(&[
                (
                    "the bar drawn on its layer surface",
                    w.presented_layer_surface(),
                ),
                (
                    "the taskbar bound",
                    w.bound("zwlr_foreign_toplevel_manager_v1").is_some(),
                ),
                (
                    "the window's app id",
                    w.events("zwlr_foreign_toplevel_handle_v1", "app_id")
                        .count()
                        >= 1,
                ),
                (
                    "the workspaces bound",
                    w.bound("ext_workspace_manager_v1").is_some(),
                ),
                (
                    "the policy's workspaces named",
                    w.events("ext_workspace_handle_v1", "name").count() >= WORKSPACES,
                ),
            ])
        },
    },
    RealClient {
        program: "wofi",
        args: &["--dmenu"],
        runs: Runs::Stays,
        config: &[],
        input: Some(WOFI_ENTRIES),
        interfaces: &LAYER,
        switches: false,
        judge: |w| {
            missing(&[
                (
                    "the layer shell bound",
                    w.bound("zwlr_layer_shell_v1").is_some(),
                ),
                (
                    "its menu drawn on its layer surface",
                    w.presented_layer_surface(),
                ),
                (
                    "the keyboard's focus",
                    w.events("wl_keyboard", "enter").count() >= 1,
                ),
            ])
        },
    },
    RealClient {
        program: "wdisplays",
        args: &[],
        runs: Runs::Stays,
        config: &[],
        input: None,
        interfaces: &OUTPUT_MANAGEMENT,
        switches: false,
        judge: |w| {
            missing(&[
                (
                    "the output manager bound",
                    w.bound("zwlr_output_manager_v1").is_some(),
                ),
                (
                    "a head named",
                    w.events("zwlr_output_head_v1", "name").count() >= 1,
                ),
                (
                    "the manager's done",
                    w.events("zwlr_output_manager_v1", "done").count() >= 1,
                ),
                ("its window drawn", w.presented_xdg_toplevel()),
            ])
        },
    },
    RealClient {
        program: "fcitx5",
        args: &[],
        runs: Runs::Stays,
        config: &[],
        input: None,
        interfaces: &FOREIGN_TOPLEVEL,
        switches: true,
        judge: |w| {
            // Each handle's states in turn (`array[0]`: none, so not activated; the windows are
            // neither maximized nor minimized, so another is `activated` alone).
            let mut states: BTreeMap<u32, Vec<&str>> = BTreeMap::new();
            for m in w.events("zwlr_foreign_toplevel_handle_v1", "state") {
                states
                    .entry(m.id)
                    .or_default()
                    .push(m.args.first().map_or("", String::as_str));
            }
            let left = states.values().any(|s| {
                s.split_last().is_some_and(|(last, before)| {
                    *last == NO_STATE && before.iter().any(|s| *s != NO_STATE)
                })
            });
            let taken = states
                .values()
                .any(|s| s.last().is_some_and(|last| *last != NO_STATE));
            missing(&[
                (
                    "foreign-toplevel bound",
                    w.bound("zwlr_foreign_toplevel_manager_v1").is_some(),
                ),
                (
                    "both applications' handles",
                    w.events("zwlr_foreign_toplevel_handle_v1", "app_id")
                        .count()
                        >= 2,
                ),
                ("the first application's handle left active", left),
                ("another handle active at the end", left && taken),
            ])
        },
    },
];

/// What `checks` lacks (the names of those that do not hold), or `None`.
fn missing(checks: &[(&str, bool)]) -> Option<String> {
    let lacking: Vec<&str> = checks
        .iter()
        .filter(|(_, holds)| !holds)
        .map(|(what, _)| *what)
        .collect();
    (!lacking.is_empty()).then(|| lacking.join(", "))
}

/// How a client's turn went.
enum Outcome {
    Passed,
    Skipped,
    Failed(String),
}

#[test]
#[ignore = "the real shell clients (m6-plan C-29): the full tier, or alone with \
            `scripts/check-gpu.sh -p kokewm --run-ignored only \
            -E 'test(=nested_real_shell_clients::nested_real_shell_clients)'`"]
fn nested_real_shell_clients() {
    let mut p = CsPolicy::start(Artifacts::new("nested_real_shell_clients"));
    let _first = map_app(&mut p, APPS[0]);
    let mut second: Option<ClientToplevel> = None;
    let mut lines = vec![format!("build {}", build_of(&p.s.kokewm.log()))];
    let mut failed = Vec::new();
    for client in &CLIENTS {
        let (outcome, wire) = turn(&mut p, client, &mut second);
        let what = match &outcome {
            Outcome::Passed => "passed".to_owned(),
            Outcome::Skipped if may_skip(client.program) => "skipped: not installed".to_owned(),
            Outcome::Skipped => {
                failed.push(format!(
                    "{}: not installed (name it in {SKIP_VAR} to skip it)",
                    client.program
                ));
                "failed: not installed".to_owned()
            }
            Outcome::Failed(why) => {
                failed.push(format!("{}: {why}", client.program));
                format!("failed: {why}")
            }
        };
        lines.push(format!(
            "{}: {what}; {}",
            client.program,
            wire.summary(client.interfaces)
        ));
    }
    p.s.artifacts.write("summary.txt", lines.join("\n") + "\n");
    assert!(
        failed.is_empty(),
        "real clients failed: {failed:#?}; see {}",
        p.s.artifacts.dir().display()
    );
    p.s.close_from_host();
}

/// The clients a run may skip when they are not installed: their programs, separated by
/// commas (none by default).
const SKIP_VAR: &str = "KOKEWM_REAL_CLIENTS_SKIP";

/// Whether the run named `program` among the clients it may skip.
fn may_skip(program: &str) -> bool {
    std::env::var(SKIP_VAR).is_ok_and(|v| v.split(',').any(|p| p.trim() == program))
}

/// A window of the test client with `app_id`, mapped and shown.
fn map_app(p: &mut CsPolicy, app_id: &str) -> ClientToplevel {
    p.c.map_with(WINDOW, |c, t| c.set_app_id(t, app_id).expect("an app id"))
}

/// The build ID kokewm logged at its start.
fn build_of(log: &str) -> &str {
    log.lines()
        .find_map(|l| l.split_once(" build=").map(|(_, rest)| rest))
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or("unknown")
}

/// `client`'s turn: started in the session's sandbox against kokewm's socket, judged by its
/// traffic, and ended (or waited for, when it ends by itself).
fn turn(
    p: &mut CsPolicy,
    client: &RealClient,
    second: &mut Option<ClientToplevel>,
) -> (Outcome, ClientWire) {
    if !installed(client.program) {
        return (Outcome::Skipped, ClientWire::default());
    }
    let config_home = p.s.sway.dir(SandboxDir::Config);
    for (path, contents) in client.config {
        let path = config_home.join(path);
        fs::create_dir_all(path.parent().expect("a directory")).expect("the config directory");
        fs::write(&path, contents).expect("the client's configuration");
    }
    let wire_log = p.s.artifacts.path(&format!("{}.log", client.program));
    let out_log = p.s.artifacts.path(&format!("{}.out", client.program));
    let mut command = p.s.sway.command(client.program);
    command
        .args(client.args)
        .env("WAYLAND_DISPLAY", p.s.kokewm.socket())
        .env_remove("SWAYSOCK")
        .env("WAYLAND_DEBUG", "1")
        .env("GDK_BACKEND", "wayland")
        .env("GTK_A11Y", "none")
        .env("NO_AT_BRIDGE", "1")
        .stdout(fs::File::create(&out_log).expect("the client's output"))
        .stderr(fs::File::create(&wire_log).expect("the client's log"))
        .process_group(0);
    if client.input.is_some() {
        command.stdin(Stdio::piped());
    }
    p.s.sway.assert_in_sandbox(&command);
    let mut child = Started(
        command
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {}: {e}", client.program)),
    );
    if let Some(input) = client.input {
        use std::io::Write as _;
        let mut stdin = child.0.stdin.take().expect("the client's input");
        stdin
            .write_all(input.as_bytes())
            .expect("the client's input");
    }
    let wire = || ClientWire::of(&fs::read_to_string(&wire_log).unwrap_or_default());
    if client.switches {
        let bound = poll(CLIENT_TIMEOUT, POLL, || {
            let w = wire();
            (w.bound("zwlr_foreign_toplevel_manager_v1").is_some()
                && w.events("zwlr_foreign_toplevel_handle_v1", "done").count() >= 1)
                .then_some(())
        });
        if bound.is_none() {
            child.end();
            return (
                Outcome::Failed("no foreign-toplevel handle before the switch".into()),
                wire(),
            );
        }
        if second.is_none() {
            *second = Some(map_app(p, APPS[1]));
        }
    }
    let judged = poll(CLIENT_TIMEOUT, POLL, || {
        look(
            client.runs,
            || child.0.try_wait().ok().flatten().is_some(),
            || (client.judge)(&wire()),
        )
    });
    let outcome = match client.runs {
        Runs::Once => {
            let status = poll(END_TIMEOUT, POLL, || child.0.try_wait().ok().flatten());
            let listed = fs::read_to_string(&out_log)
                .unwrap_or_default()
                .lines()
                .any(|l| !l.trim().is_empty());
            match (judged, status) {
                (_, None) => Outcome::Failed(format!("did not end within {END_TIMEOUT:?}")),
                (_, Some(s)) if !s.success() => Outcome::Failed(format!("ended with {s}")),
                (Some(Some(lacking)), _) => Outcome::Failed(format!("lacks {lacking}")),
                (None, _) => Outcome::Failed(format!("not judged within {CLIENT_TIMEOUT:?}")),
                (Some(None), _) if !listed => Outcome::Failed("printed nothing".into()),
                (Some(None), _) => Outcome::Passed,
            }
        }
        Runs::Stays => {
            let early = if judged == Some(None) {
                poll(GRACE, POLL, || {
                    harmed(
                        || child.0.try_wait().ok().flatten().map(|s| s.to_string()),
                        || wire().events("wl_display", "error").count(),
                    )
                })
            } else {
                child
                    .0
                    .try_wait()
                    .ok()
                    .flatten()
                    .map(|s| format!("ended by itself with {s}"))
            };
            child.end();
            match (judged, early) {
                (_, Some(why)) => Outcome::Failed(why),
                (Some(None), None) => Outcome::Passed,
                _ => Outcome::Failed(format!(
                    "lacks {} after {CLIENT_TIMEOUT:?}",
                    (client.judge)(&wire()).unwrap_or_default()
                )),
            }
        }
    };
    (outcome, wire())
}

/// One look at a client's turn: whether it `ended` (one that ends by itself), then what its
/// traffic is `lacking`; `Some` once the turn is to be judged (nothing lacks, or it ended).
/// In that order: a client that ends while its traffic is read is looked at again, on all of
/// it.
fn look(
    runs: Runs,
    ended: impl FnOnce() -> bool,
    lacking: impl FnOnce() -> Option<String>,
) -> Option<Option<String>> {
    let ended = runs == Runs::Once && ended();
    let lacking = lacking();
    (lacking.is_none() || ended).then_some(lacking)
}

/// One look at a client that stays, in its [`GRACE`] after its traffic passed: `Some(why)`
/// once it is to fail, because kokeWM sent it a protocol error (`errors`: the
/// `wl_display.error` events of its traffic) or it `ended` (how, said); `None` while it stays
/// unharmed. In that order, as [`look`]'s: a client that ends is read whole.
fn harmed(
    ended: impl FnOnce() -> Option<String>,
    errors: impl FnOnce() -> usize,
) -> Option<String> {
    let ended = ended();
    match (errors(), ended) {
        (0, None) => None,
        (0, Some(how)) => Some(format!("ended by itself with {how}")),
        (n, _) => Some(format!("received {n} protocol error(s) from kokeWM")),
    }
}

/// Whether `program` is on PATH.
fn installed(program: &str) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| {
        dir.join(program)
            .metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    })
}

/// A client the test started in a process group of its own; dropping it ends the group.
struct Started(Child);

impl Started {
    fn group(&self) -> Pid {
        Pid::from_raw(i32::try_from(self.0.id()).expect("a pid fits in i32"))
    }

    /// SIGTERM to the group, then SIGKILL if the client has not ended within [`END_TIMEOUT`].
    fn end(&mut self) {
        if self.0.try_wait().ok().flatten().is_some() {
            return;
        }
        let _ = killpg(self.group(), Signal::SIGTERM);
        if poll(END_TIMEOUT, POLL, || self.0.try_wait().ok().flatten()).is_none() {
            let _ = killpg(self.group(), Signal::SIGKILL);
            let _ = self.0.wait();
        }
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::client_wire::samples::{Lack, layer_surface, xdg_toplevel};

    /// A client that ends while its traffic is read is looked at again, on the whole of its
    /// traffic: it ended after the read, so the read may have missed its last lines.
    #[test]
    fn a_client_that_ends_while_its_traffic_is_read_is_looked_at_again() {
        let ended = Cell::new(false);
        let first = look(
            Runs::Once,
            || ended.get(),
            || {
                ended.set(true);
                Some("a head named".to_owned())
            },
        );
        assert_eq!(first, None, "ended during the read: not judged yet");
        assert_eq!(look(Runs::Once, || ended.get(), || None), Some(None));
        assert_eq!(
            look(Runs::Once, || true, || Some("a head named".to_owned())),
            Some(Some("a head named".to_owned())),
            "ended before the read: judged on what it lacks"
        );
    }

    /// A client that stays is judged once it lacks nothing, whether it ended or not.
    #[test]
    fn a_client_that_stays_is_judged_on_its_traffic_alone() {
        assert_eq!(look(Runs::Stays, || true, || Some("x".to_owned())), None);
        assert_eq!(look(Runs::Stays, || false, || None), Some(None));
    }

    const FCITX5: usize = 5;

    fn fcitx5_log(states: &[(u32, &str)]) -> String {
        let mut log = String::from(
            "[1.000]  -> wl_registry#2.bind(9, \"zwlr_foreign_toplevel_manager_v1\", 3, new id [unknown]#12)\n",
        );
        for id in [4278190080u32, 4278190081] {
            log.push_str(&format!(
                "[1.001] zwlr_foreign_toplevel_handle_v1#{id}.app_id(\"kokewm-real\")\n"
            ));
        }
        for (id, state) in states {
            log.push_str(&format!(
                "[1.002] zwlr_foreign_toplevel_handle_v1#{id}.state({state})\n"
            ));
        }
        log
    }

    /// fcitx5's turn passes on the switch of the active application: the first window's
    /// handle left active, the second's taken active.
    #[test]
    fn fcitx5_is_judged_on_the_switch_of_the_active_application() {
        let judge = CLIENTS[FCITX5].judge;
        assert_eq!(CLIENTS[FCITX5].program, "fcitx5");
        let (a, b) = (4278190080, 4278190081);
        let switched = fcitx5_log(&[(a, "array[4]"), (b, "array[4]"), (a, "array[0]")]);
        assert_eq!(judge(&ClientWire::of(&switched)), None);
        // The second window comes inactive and the first is told its state again: no switch.
        let unswitched = fcitx5_log(&[(a, "array[4]"), (b, "array[0]"), (a, "array[4]")]);
        assert!(
            judge(&ClientWire::of(&unswitched)).is_some(),
            "no switch of the active application passes"
        );
    }

    /// A client that stays fails if kokeWM sends it a protocol error or it ends in its grace,
    /// even after its traffic passed (one that was refused its first commit and then died).
    #[test]
    fn a_client_that_stays_is_harmed_by_an_error_or_its_end_in_its_grace() {
        assert_eq!(harmed(|| None, || 0), None);
        let ended = harmed(|| Some("exit status: 1".to_owned()), || 0).expect("harmed");
        assert!(
            ended.contains("ended by itself with exit status: 1"),
            "{ended}"
        );
        let error = harmed(|| None, || 1).expect("harmed");
        assert!(error.contains("protocol error"), "{error}");
        let both = harmed(|| Some("signal: 6 (SIGABRT)".to_owned()), || 1).expect("harmed");
        assert!(both.contains("protocol error"), "{both}");
        let read = Cell::new(false);
        let _ = harmed(
            || {
                read.set(true);
                None
            },
            || {
                assert!(read.get(), "the end is looked at before the traffic");
                0
            },
        );
    }

    /// The protocol error a client receives is in its traffic (libwayland's line of it).
    #[test]
    fn a_protocol_error_is_read_of_the_traffic() {
        let w = ClientWire::of(
            "[2.000]  {Display Queue} wl_display#1.error(wl_surface#39, 2, \"no buffer\")\n",
        );
        assert_eq!(w.events("wl_display", "error").count(), 1);
    }

    const WAYBAR_AT: usize = 2;
    const WOFI_AT: usize = 3;
    const WDISPLAYS_AT: usize = 4;

    /// What waybar's judge reads besides its bar's surface: the taskbar and the workspaces.
    fn waybar_lists() -> String {
        let mut log = String::from(
            "[1.000]  -> wl_registry#2.bind(9, \"zwlr_foreign_toplevel_manager_v1\", 3, new id [unknown]#12)\n\
             [1.000]  -> wl_registry#2.bind(10, \"ext_workspace_manager_v1\", 1, new id [unknown]#13)\n\
             [1.000] zwlr_foreign_toplevel_handle_v1#4278190080.app_id(\"kokewm-real-a\")\n",
        );
        for n in 0..WORKSPACES {
            log.push_str(&format!(
                "[1.000] ext_workspace_handle_v1#{}.name(\"{n}\")\n",
                4278190081 + n
            ));
        }
        log
    }

    /// What wofi's judge reads besides its menu's surface: the layer shell and the keyboard.
    fn wofi_lists() -> String {
        "[1.000]  -> wl_registry#2.bind(11, \"zwlr_layer_shell_v1\", 4, new id [unknown]#14)\n\
         [1.010] wl_keyboard#20.enter(5, wl_surface#39, array[0])\n"
            .to_owned()
    }

    /// What wdisplays's judge reads besides its window: the heads, `done` when `done`.
    fn wdisplays_lists(done: bool) -> String {
        let mut log = String::from(
            "[1.000]  -> wl_registry#2.bind(12, \"zwlr_output_manager_v1\", 4, new id [unknown]#15)\n\
             [1.000] zwlr_output_head_v1#4278190100.name(\"HEADLESS-1\")\n",
        );
        if done {
            log.push_str("[1.000] zwlr_output_manager_v1#15.done(7)\n");
        }
        log
    }

    /// waybar and wofi pass once their layer surface is drawn, and wdisplays once its window
    /// is drawn and its heads are done: a client that was configured and stalls before it
    /// draws (or before its list is done) fails.
    #[test]
    fn the_shell_clients_are_judged_on_what_they_drew() {
        let judged = |at: usize, log: &str| (CLIENTS[at].judge)(&ClientWire::of(log));
        assert_eq!(CLIENTS[WAYBAR_AT].program, "waybar");
        assert_eq!(CLIENTS[WOFI_AT].program, "wofi");
        assert_eq!(CLIENTS[WDISPLAYS_AT].program, "wdisplays");
        let drawn = |lists: String, shell: String| lists + &shell;
        assert_eq!(
            judged(
                WAYBAR_AT,
                &drawn(waybar_lists(), layer_surface(Lack::Nothing))
            ),
            None
        );
        assert_eq!(
            judged(WOFI_AT, &drawn(wofi_lists(), layer_surface(Lack::Nothing))),
            None
        );
        assert_eq!(
            judged(
                WDISPLAYS_AT,
                &drawn(wdisplays_lists(true), xdg_toplevel(Lack::Nothing))
            ),
            None
        );
        for lack in [Lack::Ack, Lack::Buffer, Lack::Commit, Lack::Surface] {
            for (at, log) in [
                (WAYBAR_AT, drawn(waybar_lists(), layer_surface(lack))),
                (WOFI_AT, drawn(wofi_lists(), layer_surface(lack))),
                (
                    WDISPLAYS_AT,
                    drawn(wdisplays_lists(true), xdg_toplevel(lack)),
                ),
            ] {
                assert!(
                    judged(at, &log).is_some(),
                    "{} passes lacking {lack:?}",
                    CLIENTS[at].program
                );
            }
        }
        assert!(
            judged(
                WDISPLAYS_AT,
                &drawn(wdisplays_lists(false), xdg_toplevel(Lack::Nothing))
            )
            .is_some(),
            "wdisplays passes without the heads' done"
        );
    }
}

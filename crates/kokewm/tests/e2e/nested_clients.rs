// SPDX-License-Identifier: GPL-3.0-or-later
//! Real clients in kokewm (M1a acceptance 1): foot, vkcube, weston-simple-dmabuf-feedback
//! and gtk4-demo each map a window that the host shows, with both host renderers; a client
//! that ends by itself ends with 0, none reports a protocol error, and the session ends
//! with exit code 0 under `--validation fatal --census-check`.

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Stdio};
use std::time::Duration;

use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::capture_log::CaptureLog;
use crate::deadline::poll;
use crate::image::{Rect, RgbImage};
use crate::kokewm::Launch;
use crate::nested_session::{EXIT_TIMEOUT, Host, NestedSession};
use crate::pattern_window::BACKGROUND;
use crate::screen;
use crate::sway::HostRenderer;

/// How long a client may take to show its window (gtk4-demo starts slowly).
const SHOW_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a session with a client that ends by itself may run (vkcube: 600 frames).
const RUN_TIMEOUT: Duration = Duration::from_secs(60);
/// Every client draws at least this much of its window (pixels each way).
const MIN_DRAWN: u32 = 100;
/// The artifact that logs every capture.
const CAPTURES: &str = "captures.log";
const CHURN_CYCLES: usize = 50;
/// How long the churn's kokewm may run: less than nextest's limit for e2e (15 minutes).
const CHURN_WATCHDOG: Duration = Duration::from_secs(14 * 60);

/// A client of the acceptance.
struct Client {
    name: &'static str,
    /// The program that must be installed, and its package.
    program: &'static str,
    package: &'static str,
    /// The `--run` command.
    command: &'static str,
    /// The client ends by itself (kokewm then exits with `--exit-when-clients-exit`).
    ends: bool,
}

const CLIENTS: [Client; 4] = [
    Client {
        name: "foot",
        program: "foot",
        package: "foot",
        command: "foot --config=/dev/null -e sh -c 'sleep 3'",
        ends: true,
    },
    Client {
        name: "vkcube",
        program: "vkcube",
        package: "vulkan-tools",
        command: "vkcube --wsi wayland --c 600",
        ends: true,
    },
    Client {
        name: "weston-simple-dmabuf-feedback",
        program: "weston-simple-dmabuf-feedback",
        package: "weston",
        command: "timeout 5 weston-simple-dmabuf-feedback",
        ends: true,
    },
    Client {
        name: "gtk4-demo",
        program: "gtk4-demo",
        package: "gtk4-demos",
        command: "GTK_A11Y=none gtk4-demo",
        ends: false,
    },
];

#[test]
fn nested_acceptance_clients() {
    assert_clients_installed();
    for renderer in HostRenderer::ALL {
        for client in &CLIENTS {
            let test = format!("nested_acceptance_clients/{renderer:?}-{}", client.name);
            let artifacts = Artifacts::new(&test);
            let client_log = artifacts.path("client.log");
            let command = logged(client.command, &client_log);
            let mut args = vec!["--run", command.as_str()];
            if client.ends {
                args.push("--exit-when-clients-exit");
            }
            let mut s = NestedSession::start(artifacts, Host::full_hd(renderer, 1.0), &args);
            let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
            let window = wait_for_client_window(&s, &mut captures, "window", &test);
            s.artifacts.write("window.ppm", window.to_ppm());
            if client.ends {
                s.expect_exit(0, RUN_TIMEOUT);
                let log = s.kokewm.log();
                let statuses = client_exit_statuses(&log);
                assert!(
                    matches!(statuses[..], [status] if status.ends_with(", 0)")),
                    "{test}: the client's exits: {statuses:?}"
                );
            } else {
                s.kokewm.signal(Signal::SIGTERM);
                s.expect_exit(0, EXIT_TIMEOUT);
            }
            let output = fs::read_to_string(&client_log).unwrap_or_default();
            let errors = protocol_errors(&output);
            assert!(errors.is_empty(), "{test}: {errors:?}");
            s.assert_acks_in_order();
        }
    }
}

/// Opens and closes each client 50 times in one session on the GLES2 host (M1a acceptances
/// 1 and 6).
#[test]
#[ignore = "heavy (200 client starts, several minutes): run with the user's permission, \
            `scripts/check-gpu.sh -p kokewm --run-ignored only nested_acceptance_clients_churn_gles2`"]
fn nested_acceptance_clients_churn_gles2() {
    clients_churn("nested_acceptance_clients_churn_gles2", HostRenderer::Gles2);
}

/// Opens and closes each client 50 times in one session on the Vulkan host (M1a acceptances
/// 1 and 6).
#[test]
#[ignore = "heavy (200 client starts, several minutes): run with the user's permission, \
            `scripts/check-gpu.sh -p kokewm --run-ignored only nested_acceptance_clients_churn_vulkan`"]
fn nested_acceptance_clients_churn_vulkan() {
    clients_churn(
        "nested_acceptance_clients_churn_vulkan",
        HostRenderer::Vulkan,
    );
}

/// Opens and closes each client [`CHURN_CYCLES`] times in one session of kokewm on a host
/// with `renderer`: every window shows and goes, no client reports a protocol error, and the
/// session ends with exit code 0 under `--validation fatal --census-check`. One host per
/// test, as nextest ends an e2e test after 15 minutes.
fn clients_churn(test: &str, renderer: HostRenderer) {
    assert_clients_installed();
    let artifacts = Artifacts::new(test);
    let log = artifacts.path("clients.log");
    let host = Host::full_hd(renderer, 1.0);
    let launch = Launch {
        watchdog: CHURN_WATCHDOG,
        ..Launch::default()
    };
    let mut s = NestedSession::start_with(artifacts, host, &[], launch);
    let mut captures = CaptureLog::new(&s.artifacts, CAPTURES);
    for client in &CLIENTS {
        for cycle in 0..CHURN_CYCLES {
            let what = format!("{} (cycle {cycle})", client.name);
            let command = s
                .sway
                .command("sh")
                .args(["-c", &logged(client.command, &log)])
                .env("WAYLAND_DISPLAY", s.kokewm.socket())
                .env("GDK_BACKEND", "wayland")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .process_group(0)
                .spawn()
                .unwrap_or_else(|e| panic!("cannot start {what}: {e}"));
            let mut started = StartedClient(command);
            let step = format!("{}-{cycle}", client.name);
            wait_for_client_window(&s, &mut captures, &format!("{step}-window"), &what);
            started.terminate(&what);
            let cleared = screen::wait_logged(
                &s.sway,
                SHOW_TIMEOUT,
                &mut captures,
                &format!("{step}-cleared"),
                |screen| screen.bounding_box(BACKGROUND).is_none(),
            );
            assert!(cleared.is_ok(), "{what}: the window stays on the screen");
        }
    }
    s.close_from_host();
    s.assert_acks_in_order();
    let output = fs::read_to_string(&log).expect("the clients' log");
    let errors = protocol_errors(&output);
    assert!(errors.is_empty(), "{test}: {errors:?}");
}

/// A client the test started in a process group of its own; dropping it kills the group.
struct StartedClient(Child);

impl StartedClient {
    fn group(&self) -> Pid {
        Pid::from_raw(i32::try_from(self.0.id()).expect("a pid fits in i32"))
    }

    /// Sends SIGTERM to the group and waits for the client to end.
    ///
    /// # Panics
    /// If it does not end within `EXIT_TIMEOUT`.
    fn terminate(&mut self, what: &str) {
        let _ = killpg(self.group(), Signal::SIGTERM);
        let ended = poll(EXIT_TIMEOUT, Duration::from_millis(50), || {
            self.0.try_wait().ok().flatten()
        });
        assert!(
            ended.is_some(),
            "{what} did not end on SIGTERM within {EXIT_TIMEOUT:?}"
        );
    }
}

impl Drop for StartedClient {
    fn drop(&mut self) {
        let _ = killpg(self.group(), Signal::SIGKILL);
        let _ = self.0.wait();
    }
}

/// Waits until the screen shows a client's window, logging each capture in `captures` as
/// `step`; returns its drawn part.
fn wait_for_client_window(
    s: &NestedSession,
    captures: &mut CaptureLog,
    step: &str,
    what: &str,
) -> RgbImage {
    match screen::wait_logged(&s.sway, SHOW_TIMEOUT, captures, step, |screen| {
        client_window(screen).is_some()
    }) {
        Ok(screen) => {
            let rect = client_window(&screen).expect("the accepted screen has a window");
            screen.crop(rect)
        }
        Err(last) => {
            s.artifacts.write("screen.ppm", last.to_ppm());
            let log = s.kokewm.log();
            panic!(
                "{what}: no client window shown within {SHOW_TIMEOUT:?}; drawn pixels span \
                 {:?}; the clients kokewm started exited: {:?}; see {}",
                last.bounding_box(BACKGROUND),
                client_exit_statuses(&log),
                s.artifacts.dir().display()
            )
        }
    }
}

/// The drawn pixels, if they make a client's window: kokeWM draws nothing but windows on
/// its black background, so with one client they are that client's. They must span at
/// least `MIN_DRAWN` each way and fill at least half of that. (Where they start depends on
/// the client: weston-simple-dmabuf-feedback is fullscreen and draws only the middle
/// half of its surface.)
fn client_window(screen: &RgbImage) -> Option<Rect> {
    let rect = screen.bounding_box(BACKGROUND)?;
    let drawn = screen.count_not(BACKGROUND, rect);
    let large = rect.w >= MIN_DRAWN && rect.h >= MIN_DRAWN;
    let filled = drawn * 2 >= (rect.w * rect.h) as usize;
    (large && filled).then_some(rect)
}

/// `command` for `sh -c`, its output appended to `log`.
fn logged(command: &str, log: &Path) -> String {
    format!("{command} >>'{}' 2>&1", log.display())
}

/// The exit statuses kokewm logged for the clients it started (`status=Exited(Pid(..), 0)`),
/// in order.
fn client_exit_statuses(log: &str) -> Vec<&str> {
    log.lines()
        .filter(|l| l.contains(" client exited "))
        .filter_map(|l| Some(l.split_once(" status=")?.1))
        .collect()
}

/// The lines of a client's output that report a Wayland protocol error: libwayland's
/// `interface@id: error N: message`, and toolkits' "Protocol error".
fn protocol_errors(output: &str) -> Vec<&str> {
    output
        .lines()
        .filter(|l| {
            l.to_ascii_lowercase().contains("protocol error")
                || l.split_once(": error ")
                    .is_some_and(|(object, _)| object.rsplit_once('@').is_some())
        })
        .collect()
}

/// Fails with the packages to install if a client is missing.
fn assert_clients_installed() {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let missing: Vec<String> = CLIENTS
        .iter()
        .filter(|c| !std::env::split_paths(&path).any(|dir| is_executable(&dir.join(c.program))))
        .map(|c| format!("{} (package {})", c.program, c.package))
        .collect();
    assert!(
        missing.is_empty(),
        "install the acceptance clients: {}",
        missing.join(", ")
    );
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[test]
fn a_logged_command_may_start_with_variables() {
    let artifacts = Artifacts::new("a_logged_command_may_start_with_variables");
    let log = artifacts.path("client.log");
    let status = std::process::Command::new("sh")
        .args(["-c", &logged("GREETING=hello sh -c 'echo $GREETING'", &log)])
        .status()
        .expect("sh runs");
    assert!(status.success(), "{status}");
    assert_eq!(std::fs::read_to_string(&log).expect("the log"), "hello\n");
}

#[test]
fn client_exits_and_protocol_errors_are_found_in_the_logs() {
    let log = "\
2026-09-29T15:54:39.881570Z  INFO kokewm_core::app::launch: started client pid=107191 cmd=\"foot\"
2026-09-29T15:54:42.910298Z  INFO kokewm_core::app::launch: client exited pid=107191 status=Exited(Pid(107191), 0)
2026-09-29T15:54:42.910341Z  INFO kokewm_core::app::nested: every client is gone
";
    assert_eq!(client_exit_statuses(log), ["Exited(Pid(107191), 0)"]);

    let output = "\
(gtk4-demo:108460): Gdk-WARNING **: Cannot get portal version: GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: none
xdg_toplevel@12: error 0: invalid size
Gdk-Message: 00:54:56.572: Error 71 (Protocol error) dispatching to Wayland display.
";
    let errors = protocol_errors(output);
    assert_eq!(errors.len(), 2, "{errors:?}");
    assert!(errors[0].starts_with("xdg_toplevel@12"));
}

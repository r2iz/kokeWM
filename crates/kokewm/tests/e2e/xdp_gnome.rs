// SPDX-License-Identifier: GPL-3.0-or-later
//! X5 (m3-plan 3 の 14, Z8): xdg-desktop-portal and xdg-desktop-portal-gnome (xdp-gnome) on
//! the private session bus of a headless sway, against the spike's fake Mutter or a headless
//! mutter. Every process runs in the session's sandbox: its session bus (which activates
//! only the portal stack from the test's service files), a private system bus and a private
//! PipeWire; xdp-gnome's dialogs open on the headless sway.
//!
//! A python scenario (`docs/research/evidence/m3-x5/x5.py`) plays the application and the
//! compositor's D-Bus side, records what xdp-gnome calls, and asks this test, on its
//! standard output, for the keys a user would press in a dialog; the test types them on the
//! sway's virtual keyboard and answers on the scenario's standard input.

use std::ffi::OsString;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use kokewm_core::testkit::daemons::{BusKind, PrivateBus, PrivatePipeWire};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::deadline::{Deadline, poll};
use crate::sway::{HeadlessSway, HostRenderer};

/// How long a scenario may run.
const SCENARIO_TIMEOUT: Duration = Duration::from_secs(240);
/// How often the scenario's end is looked for.
const POLL: Duration = Duration::from_millis(100);
/// How long a process may take to end after SIGTERM.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// The prefix of a scenario's request for keys: `X5-KEYS <combo> <combo>...`, each combo
/// Linux key codes (`testkit::input_codes`) joined by `+` (pressed in order, released in reverse).
const KEYS_REQUEST: &str = "X5-KEYS ";
/// The name of the headless mutter's Wayland socket in the sandbox's runtime directory.
const MUTTER_DISPLAY: &str = "x5-mutter";

/// The spike's directory: the scenario, the fake Mutter and the recorded contract.
fn evidence() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/research/evidence/m3-x5")
}

/// The portal stack, activated on the session bus from its installed programs (m3-plan
/// 6.2): the frontend, the GNOME backend and the permission store.
pub(crate) fn portal_services() -> Vec<(String, String)> {
    [
        (
            "org.freedesktop.portal.Desktop",
            "/usr/lib/xdg-desktop-portal",
        ),
        (
            "org.freedesktop.impl.portal.desktop.gnome",
            "/usr/lib/xdg-desktop-portal-gnome",
        ),
        (
            "org.freedesktop.impl.portal.PermissionStore",
            "/usr/lib/xdg-permission-store",
        ),
    ]
    .map(|(name, exec)| (name.to_owned(), exec.to_owned()))
    .to_vec()
}

/// The session services the desktop installs (`/usr/local/share/dbus-1/services`, then
/// `/usr/share`, the first file of a name winning: what `<standard_session_servicedirs/>`
/// would add to the sandbox's empty `XDG_DATA_HOME`), as `(name, command line)`, but for those
/// that mount FUSE file systems in the runtime directory (the document portal, gvfs): the bus
/// then answers ServiceUnknown for them, as the test's own bus does. A service file that fails
/// in their place does not do: the portal refuses to start when the document portal's
/// activation fails (README, 4).
fn installed_services() -> Vec<(String, String)> {
    const LEFT_OUT: [&str; 2] = ["org.freedesktop.portal.Documents", "org.gtk.vfs.Daemon"];
    let mut services: Vec<(String, String)> = Vec::new();
    for dir in [
        "/usr/local/share/dbus-1/services",
        "/usr/share/dbus-1/services",
    ] {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        files.sort();
        for file in files {
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            let key = |k: &str| {
                text.lines()
                    .find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_owned()))
            };
            if let (Some(name), Some(exec)) = (key("Name="), key("Exec=")) {
                let known = services.iter().any(|(n, _)| *n == name);
                if !known && !LEFT_OUT.contains(&name.as_str()) {
                    services.push((name, exec));
                }
            }
        }
    }
    services
}

/// A headless sway whose session bus activates `services`, with a private system bus and
/// a private PipeWire in its sandbox. Dropped in field order: the daemons, then the session.
struct PortalSession {
    pipewire: PrivatePipeWire,
    system: PrivateBus,
    sway: HeadlessSway,
}

impl PortalSession {
    /// Starts the session; its logs (sway's, and the bus's with what the activated services
    /// print) go to `artifacts` when it ends.
    fn start(services: &[(String, String)], artifacts: &Artifacts) -> Self {
        let mut sway =
            HeadlessSway::start_with_services(HostRenderer::Gles2, 1280, 720, 1.0, services);
        sway.keep_logs_in(artifacts.dir());
        sway.add_input_devices();
        let system = PrivateBus::start(sway.sandbox(), BusKind::System, &[])
            .unwrap_or_else(|e| panic!("the private system bus: {e}"));
        let pipewire = PrivatePipeWire::start(sway.sandbox())
            .unwrap_or_else(|e| panic!("the private PipeWire: {e}"));
        Self {
            pipewire,
            system,
            sway,
        }
    }

    /// A command in the session, with the system bus and PipeWire of the sandbox.
    fn command(&self, program: &str) -> Command {
        let mut command = self.sway.command(program);
        let (var, address) = self.system.env();
        command.env(var, address).envs(self.pipewire.env());
        command
    }

    /// Starts a headless mutter in the sandbox, its Wayland socket [`MUTTER_DISPLAY`], with
    /// one virtual monitor and the sandbox's buses and PipeWire. It takes the Mutter names
    /// on the session bus.
    fn start_mutter(&self, artifacts: &Artifacts) -> Process {
        let log = std::fs::File::create(artifacts.path("mutter.log")).expect("mutter's log");
        let mut command = self.command("mutter");
        command
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("SWAYSOCK")
            .env("GSETTINGS_BACKEND", "memory")
            .args([
                "--headless",
                "--wayland",
                "--no-x11",
                "--wayland-display",
                MUTTER_DISPLAY,
                "--virtual-monitor",
                "1280x720",
            ])
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("a second log handle"))
            .stderr(log);
        self.sway.assert_in_sandbox(&command);
        let child = Process::spawn(command);
        let socket = self.sway.runtime_dir().join(MUTTER_DISPLAY);
        assert!(
            poll(Duration::from_secs(20), Duration::from_millis(100), || {
                socket.exists().then_some(())
            })
            .is_some(),
            "mutter did not listen on {}",
            socket.display()
        );
        child
    }

    /// Runs `x5.py <scenario> <artifacts>` in the session (with `env` added), typing the
    /// keys it asks for, and returns how it ended.
    fn run_scenario(
        &mut self,
        scenario: &str,
        env: &[(&str, OsString)],
        artifacts: &Artifacts,
    ) -> ExitStatus {
        let stderr = std::fs::File::create(artifacts.path("scenario.err")).expect("a log");
        let mut command = self.command("python3");
        command
            .arg(evidence().join("x5.py"))
            .arg(scenario)
            .arg(artifacts.dir())
            .envs(env.iter().map(|(k, v)| (k, v)))
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PYTHONUNBUFFERED", "1")
            // X5's exploration: a photograph of the dialog after each key.
            .envs(std::env::var_os("X5_EXPLORE").map(|v| ("X5_EXPLORE", v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr);
        self.sway.assert_in_sandbox(&command);
        let mut process = Process::spawn(command);
        let mut answers = process.child.stdin.take().expect("the scenario's stdin");
        let lines = read_lines(process.child.stdout.take().expect("its stdout"));
        let deadline = Deadline::after(SCENARIO_TIMEOUT);
        let mut transcript = String::new();
        // A process the scenario left may hold its standard output: its end is the
        // scenario's, not the pipe's.
        let status = loop {
            match lines.recv_timeout(POLL) {
                Ok(line) => {
                    transcript.push_str(&line);
                    transcript.push('\n');
                    if let Some(combos) = line.strip_prefix(KEYS_REQUEST) {
                        self.type_combos(combos);
                        answer(&mut answers, "ok");
                    }
                    continue;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => std::thread::sleep(POLL),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            if let Some(status) = process.try_wait() {
                break status;
            }
            if deadline.passed() {
                artifacts.write("scenario.out", &transcript);
                panic!(
                    "the scenario {scenario} did not end within {SCENARIO_TIMEOUT:?}; see {}",
                    artifacts.dir().display()
                );
            }
        };
        while let Ok(line) = lines.try_recv() {
            transcript.push_str(&line);
            transcript.push('\n');
        }
        artifacts.write("scenario.out", &transcript);
        status
    }

    /// Types `combos` (`29+15 28`: Ctrl+Tab, then Enter) on the sway's virtual keyboard.
    fn type_combos(&mut self, combos: &str) {
        for combo in combos.split_whitespace() {
            let keys: Vec<u32> = combo
                .split('+')
                .map(|k| k.parse().unwrap_or_else(|_| panic!("a key code: {combo}")))
                .collect();
            self.sway
                .input()
                .key_combo(&keys)
                .unwrap_or_else(|e| panic!("{combo}: {e:?}"));
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

fn answer(to: &mut ChildStdin, line: &str) {
    // A scenario that ended already does not read it.
    let _ = writeln!(to, "{line}");
    let _ = to.flush();
}

/// The lines of `from`, read on a thread of their own, until it ends.
fn read_lines(from: impl std::io::Read + Send + 'static) -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(from).lines() {
            let Ok(line) = line else { break };
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    receiver
}

/// A process the test started in a process group of its own, ended with its group when
/// dropped.
struct Process {
    child: Child,
}

impl Process {
    fn spawn(mut command: Command) -> Self {
        use std::os::unix::process::CommandExt as _;
        let child = command
            .process_group(0)
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {command:?}: {e}"));
        Self { child }
    }

    fn try_wait(&mut self) -> Option<ExitStatus> {
        self.child
            .try_wait()
            .expect("the process can be waited for")
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let group = Pid::from_raw(i32::try_from(self.child.id()).expect("a pid fits in i32"));
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = killpg(group, Signal::SIGTERM);
            let ended = poll(STOP_TIMEOUT, Duration::from_millis(20), || {
                self.child.try_wait().ok().flatten()
            });
            if ended.is_none() {
                let _ = killpg(group, Signal::SIGKILL);
                let _ = self.child.wait();
            }
        }
    }
}

/// The recorded contract `name` (`contract/<name>.txt` of the spike) and what this run
/// recorded (`<name>.txt` among the artifacts), for comparison.
fn contract(artifacts: &Artifacts, name: &str) -> (String, String) {
    let read = |path: PathBuf| {
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    (
        read(evidence().join("contract").join(format!("{name}.txt"))),
        read(artifacts.path(&format!("{name}.txt"))),
    )
}

/// m3-plan 3 の 14: the contract between xdp-gnome and the Mutter faces kokeWM will
/// implement, recorded by X5 against the fake Mutter: the names, methods, properties and
/// their order for ScreenCast (with the dialog, then with the restore token), Screenshot
/// (an interactive one the compositor does not support) and the monitors. A change of
/// xdp-gnome, xdg-desktop-portal or the permission store that changes what they ask of the
/// compositor fails here loudly (decision 10: then stop the P items and ask).
#[test]
#[ignore = "full tier (the portal stack and a sway; about a minute): scripts/check-gpu.sh --tier full"]
fn fixture_xdp_gnome_contract() {
    let artifacts = Artifacts::new("fixture_xdp_gnome_contract");
    let mut session = PortalSession::start(&portal_services(), &artifacts);

    let status = session.run_scenario("contract", &[], &artifacts);

    assert!(
        status.success(),
        "the scenario failed ({status}); see {}",
        artifacts.dir().display()
    );
    for name in ["contract-calls", "contract-portal", "contract-app"] {
        let (expected, recorded) = contract(&artifacts, name);
        assert_eq!(
            recorded,
            expected,
            "xdp-gnome's {name} changed; see {}",
            artifacts.dir().display()
        );
    }
}

/// ADR-051: what xdp-gnome asks of the compositor for an application's virtual monitor
/// (source type 4), with its dialog and then with the restore token.
#[test]
#[ignore = "X5 record (ADR-051), not a gate"]
fn fixture_xdp_gnome_virtual() {
    let artifacts = Artifacts::new("fixture_xdp_gnome_virtual");
    let mut session = PortalSession::start(&portal_services(), &artifacts);

    let status = session.run_scenario("virtual", &[], &artifacts);

    assert!(
        status.success(),
        "the scenario failed ({status}); see {}",
        artifacts.dir().display()
    );
}

/// ADR-051's record: the source type 4 of a headless mutter in the sandbox.
#[test]
#[ignore = "X5 record (ADR-051), not a gate"]
fn fixture_x5_real_mutter_virtual() {
    let artifacts = Artifacts::new("fixture_x5_real_mutter_virtual");
    let mut session = PortalSession::start(&portal_services(), &artifacts);
    let _mutter = session.start_mutter(&artifacts);

    let status = session.run_scenario(
        "mutter-virtual",
        &[("X5_MUTTER_DISPLAY", MUTTER_DISPLAY.into())],
        &artifacts,
    );

    assert!(
        status.success(),
        "{status}; see {}",
        artifacts.dir().display()
    );
}

/// X5 only (m3-plan 3 の 14): xdp-gnome against the fake Mutter without ServiceChannel and
/// org.gnome.Shell, then with org.gnome.Shell, across the names dropped and taken again.
#[test]
#[ignore = "X5 spike record (m3-plan Z8), not a gate"]
fn fixture_x5_fake_mutter_variants() {
    let artifacts = Artifacts::new("fixture_x5_fake_mutter_variants");
    let mut session = PortalSession::start(&portal_services(), &artifacts);

    let status = session.run_scenario("variants", &[], &artifacts);

    assert!(
        status.success(),
        "{status}; see {}",
        artifacts.dir().display()
    );
}

/// X5 only (m3-plan 3 の 14, R10): kokeWM's restart, the fake's ServiceChannel connection
/// (xdp-gnome's display) ending with it, under the running portal stack.
#[test]
#[ignore = "X5 spike record (m3-plan Z8), not a gate"]
fn fixture_x5_restart() {
    let artifacts = Artifacts::new("fixture_x5_restart");
    let mut session = PortalSession::start(&portal_services(), &artifacts);

    let status = session.run_scenario("restart", &[], &artifacts);

    assert!(
        status.success(),
        "{status}; see {}",
        artifacts.dir().display()
    );
}

/// X5 only (m3-plan 3 の 14, F9): a headless mutter in the sandbox, read by introspection,
/// and xdp-gnome against it.
#[test]
#[ignore = "X5 spike record (m3-plan Z8), not a gate"]
fn fixture_x5_real_mutter() {
    let artifacts = Artifacts::new("fixture_x5_real_mutter");
    let mut session = PortalSession::start(&portal_services(), &artifacts);
    let _mutter = session.start_mutter(&artifacts);

    let status = session.run_scenario(
        "mutter",
        &[("X5_MUTTER_DISPLAY", MUTTER_DISPLAY.into())],
        &artifacts,
    );

    assert!(
        status.success(),
        "{status}; see {}",
        artifacts.dir().display()
    );
}

/// X5 only (m3-plan 3 の 14, R10): the session bus activating the desktop's installed
/// services ([`installed_services`]), to see what the portal stack starts of them (the GNOME
/// helpers).
#[test]
#[ignore = "X5 spike record (m3-plan Z8), not a gate"]
fn fixture_x5_standard_services() {
    let artifacts = Artifacts::new("fixture_x5_standard_services");
    let mut session = PortalSession::start(&installed_services(), &artifacts);

    let status = session.run_scenario("standard", &[], &artifacts);

    assert!(
        status.success(),
        "{status}; see {}",
        artifacts.dir().display()
    );
}

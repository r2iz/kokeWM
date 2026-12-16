// SPDX-License-Identifier: GPL-3.0-or-later
//! The test frames of m3-plan Z12 (3 の 47, 3 の 48): a private session and system bus that
//! activate only the test's services, and a minimal private PipeWire that opens no device
//! and links two nodes without a session manager. Each runs in a sandbox under `target/`;
//! nothing reaches the user's buses or PipeWire.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use kokewm_core::testkit::daemons::{BusKind, DaemonError, PrivateBus, PrivatePipeWire};
use kokewm_core::testkit::sandbox::{Sandbox, SandboxDir};
use nix::errno::Errno;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;

use crate::deadline::{self, output_within};

const TIMEOUT: Duration = Duration::from_secs(10);

/// A fresh sandbox of `test` (short: its sockets' paths must fit a unix address).
fn sandbox(test: &str) -> Sandbox {
    Sandbox::for_test(test).expect("a sandbox")
}

/// Runs `command` (checked against `sandbox`) to its end within [`TIMEOUT`].
fn run(sandbox: &Sandbox, mut command: Command) -> Output {
    sandbox
        .check(&command)
        .expect("the command stays in the sandbox");
    output_within(command.stdin(Stdio::null()), TIMEOUT)
        .unwrap_or_else(|e| panic!("{command:?}: {e}"))
}

/// The names the bus at `address` would activate (ListActivatableNames).
fn activatable(sandbox: &Sandbox, bus: &PrivateBus) -> Vec<String> {
    let mut command = sandbox.command("busctl");
    let (var, address) = bus.env();
    command.env(var, address).args([
        "--address",
        bus.address().to_str().unwrap(),
        "--no-pager",
        "call",
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "ListActivatableNames",
    ]);
    let out = run(sandbox, command);
    assert!(out.status.success(), "{out:?}");
    // `as N "name" "name"...`
    let mut names: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect();
    names.sort();
    names
}

fn gone(pid: u32) -> bool {
    deadline::poll(TIMEOUT, Duration::from_millis(20), || {
        let state = fs::read_to_string(format!("/proc/{pid}/stat")).ok();
        let ended = state
            .as_deref()
            .and_then(|s| s.rsplit_once(") "))
            .is_none_or(|(_, rest)| rest.starts_with('Z'));
        ended.then_some(())
    })
    .is_some()
}

/// The session bus activates only what the test's service directory holds, the system bus
/// nothing; both answer at the sandbox's addresses and end with their frames. A service
/// directory outside the sandbox is refused before anything starts.
#[test]
fn fixture_private_session_and_system_buses_answer() {
    let sandbox = sandbox("buses");
    let services = sandbox.dir(SandboxDir::Data).join("dbus-1/services");
    fs::create_dir_all(&services).unwrap();
    fs::write(
        services.join("org.kokewm.Z12Test.service"),
        "[D-BUS Service]\nName=org.kokewm.Z12Test\nExec=/bin/false\n",
    )
    .unwrap();

    let session = PrivateBus::start(&sandbox, BusKind::Session, &[&services]).expect("a bus");
    let system = PrivateBus::start(&sandbox, BusKind::System, &[]).expect("a system bus");

    assert_eq!(session.address(), sandbox.bus_address());
    assert_eq!(system.address(), sandbox.system_bus_address());
    assert_eq!(
        system.env(),
        ("DBUS_SYSTEM_BUS_ADDRESS", sandbox.system_bus_address())
    );
    assert_eq!(
        activatable(&sandbox, &session),
        ["org.freedesktop.DBus", "org.kokewm.Z12Test"]
    );
    assert_eq!(activatable(&sandbox, &system), ["org.freedesktop.DBus"]);
    let pids = [session.pid(), system.pid()];
    drop((session, system));
    for pid in pids {
        assert!(gone(pid), "the bus {pid} outlives its frame");
    }

    let outside = PathBuf::from("/usr/share/dbus-1/services");
    let refused = PrivateBus::start(&sandbox, BusKind::Session, &[&outside]);
    assert!(
        matches!(refused, Err(DaemonError::Outside(_))),
        "{refused:?}"
    );
}

/// The process group of `pid` (`/proc/<pid>/stat`), `None` when it is gone.
fn process_group(pid: u32) -> Option<i32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let (_, rest) = stat.rsplit_once(") ")?;
    rest.split_whitespace().nth(2)?.parse().ok()
}

/// SIGKILLs the test's own `sleep` at `pid` when dropped, if it is still there: a failed
/// test does not leave it behind.
struct EndSleep(u32);

impl Drop for EndSleep {
    fn drop(&mut self) {
        let cmdline = fs::read(format!("/proc/{}/cmdline", self.0)).unwrap_or_default();
        if cmdline == b"sleep\x00600\x00" {
            let _ = kill(
                Pid::from_raw(i32::try_from(self.0).unwrap()),
                Signal::SIGKILL,
            );
        }
    }
}

/// The bus ends what it activated along with itself: an activated service (here one that
/// leaves a child behind and fails) runs in the bus's process group, and dropping the bus
/// ends that whole group, not only the `dbus-daemon`.
#[test]
fn fixture_private_bus_ends_what_it_activated() {
    let sandbox = sandbox("bus-group");
    let data = sandbox.dir(SandboxDir::Data);
    let services = data.join("dbus-1/services");
    fs::create_dir_all(&services).unwrap();
    let pid_file = data.join("linger.pid");
    fs::write(
        services.join("org.kokewm.Z12Linger.service"),
        format!(
            "[D-BUS Service]\nName=org.kokewm.Z12Linger\n\
             Exec=/bin/sh -c 'sleep 600 & echo $! > {}; exec /bin/false'\n",
            pid_file.display()
        ),
    )
    .unwrap();
    let bus = PrivateBus::start(&sandbox, BusKind::Session, &[&services]).expect("a bus");

    let mut command = sandbox.command("busctl");
    let (var, address) = bus.env();
    command.env(var, address).args([
        "--address",
        bus.address().to_str().unwrap(),
        "call",
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "StartServiceByName",
        "su",
        "org.kokewm.Z12Linger",
        "0",
    ]);
    // The service fails on purpose; its child stays.
    let _ = run(&sandbox, command);
    let lingering = deadline::poll(TIMEOUT, Duration::from_millis(20), || {
        fs::read_to_string(&pid_file)
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()
    })
    .expect("the activated service writes its child's pid");
    let _end = EndSleep(lingering);
    let group = bus.pid();
    assert_eq!(
        process_group(lingering),
        Some(i32::try_from(group).unwrap()),
        "the activated service's child is in the bus's process group"
    );

    drop(bus);

    assert!(
        gone(lingering),
        "the activated service's child outlives the bus"
    );
    let pgid = Pid::from_raw(i32::try_from(group).unwrap());
    let group_ended = deadline::poll(TIMEOUT, Duration::from_millis(20), || {
        (killpg(pgid, None) == Err(Errno::ESRCH)).then_some(())
    });
    assert!(
        group_ended.is_some(),
        "the bus's process group outlives the bus"
    );
}

/// The private PipeWire listens at the sandbox's remote, loads only the modules of the
/// minimal configuration, opens no sound, video or media device, and ends with its frame.
#[test]
fn fixture_private_pipewire_opens_no_device() {
    let sandbox = sandbox("pipewire");

    let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");

    assert_eq!(pipewire.remote(), sandbox.pipewire_remote());
    assert_eq!(
        pipewire.devices().expect("its descriptors"),
        Vec::<PathBuf>::new()
    );
    let mut command = sandbox.command("pw-cli");
    command.envs(pipewire.env()).args(["ls", "Module"]);
    let out = run(&sandbox, command);
    assert!(out.status.success(), "{out:?}");
    let mut modules: Vec<String> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| l.trim().strip_prefix("module.name = "))
        .map(|m| m.trim_matches('"').to_owned())
        .collect();
    modules.sort();
    assert_eq!(
        modules,
        [
            "libpipewire-module-access",
            "libpipewire-module-adapter",
            "libpipewire-module-client-node",
            "libpipewire-module-link-factory",
            "libpipewire-module-metadata",
            "libpipewire-module-protocol-native",
            "libpipewire-module-spa-node-factory",
        ]
    );
    let pid = pipewire.pid();
    drop(pipewire);
    assert!(gone(pid), "PipeWire outlives its frame");
}

/// Z12's question (m3-plan 6.2): without a session manager, a video source (videotestsrc)
/// and a consumer stream that does not link itself (GStreamer's pipewiresrc) stay apart
/// until linked by hand (`pw-link`); then the consumer takes its 30 frames.
///
/// The consumer copies each frame out and gives its buffer back at once (`always-copy`):
/// pipewiresrc 1.6 that holds a buffer (fakesink keeps the last one) can be handed that
/// same buffer again when the first frames race its PAUSED→PLAYING activation, which a
/// link by hand always does; it drops it as "not recycled" and takes no frame after the
/// first (J-1327, J-1436, J-1511; about one run in ten alone). `pw-link` exits 0 having
/// linked nothing when a port is missing, so the test waits for the consumer's input port
/// and checks the link.
#[test]
fn fixture_private_pipewire_links_two_nodes_without_a_session_manager() {
    let sandbox = sandbox("pw-link");
    let pipewire = PrivatePipeWire::start(&sandbox).expect("a PipeWire");
    let client = |program: &str, args: &[&str]| {
        let mut command = sandbox.command(program);
        command.envs(pipewire.env()).args(args);
        command
    };

    let created = run(
        &sandbox,
        client(
            "pw-cli",
            &[
                "create-node",
                "adapter",
                "{ factory.name=videotestsrc node.name=z12-source media.class=Video/Source object.linger=true }",
            ],
        ),
    );
    assert!(created.status.success(), "{created:?}");
    let mut consumer = client(
        "gst-launch-1.0",
        &[
            "-q",
            "pipewiresrc",
            "autoconnect=false",
            "client-name=z12-consumer",
            "always-copy=true",
            "!",
            "fakesink",
            "num-buffers=30",
            "sync=false",
        ],
    );
    // A fresh registry (the sandbox's cache) loads every plugin, and the V4L2 ones probe
    // /dev/video* and /dev/media* as they load: the user's camera. Only these two load.
    consumer.env("GST_PLUGIN_LOADING_WHITELIST", "coreelements,pipewire");
    sandbox
        .check(&consumer)
        .expect("the consumer stays in the sandbox");
    let mut consumer = consumer
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("gst-launch runs");
    let listed = deadline::poll(TIMEOUT, Duration::from_millis(50), || {
        let out = run(&sandbox, client("pw-link", &["--input"]));
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|l| l.starts_with("z12-consumer:"))
            .then_some(())
    });
    assert!(listed.is_some(), "the consumer's input port appears");
    assert!(
        consumer.try_wait().unwrap().is_none(),
        "the consumer takes no frame before it is linked"
    );

    let linked = run(&sandbox, client("pw-link", &["z12-source", "z12-consumer"]));
    assert!(linked.status.success(), "{linked:?}");
    let links = run(&sandbox, client("pw-link", &["--links"]));
    assert!(
        String::from_utf8_lossy(&links.stdout)
            .lines()
            .any(|l| l.trim_start().starts_with("|-> z12-consumer:")),
        "pw-link linked the source to the consumer: {links:?}"
    );
    let ended = deadline::poll(TIMEOUT, Duration::from_millis(50), || {
        consumer.try_wait().unwrap()
    });
    if ended.is_none() {
        let _ = consumer.kill();
        let _ = consumer.wait();
    }
    assert_eq!(
        ended.map(|s| s.code()),
        Some(Some(0)),
        "the consumer took its 30 frames once linked"
    );
}

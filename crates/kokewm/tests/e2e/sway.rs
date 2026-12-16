// SPDX-License-Identifier: GPL-3.0-or-later
//! A private headless sway session in a sandbox (HOME and the XDG base directories under
//! `target/e2e-rt/`) with its own session bus, and on request one virtual pointer and one
//! virtual keyboard on its seat (`testkit::host_input`).
//!
//! Nothing reaches the user's desktop: every process of the session gets a cleared
//! environment with only the sandbox's directories, bus and sockets, and the input injector
//! reaches only this sway (its guard checks the socket's directory and listener).

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, TryLockError};
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use kokewm_core::testkit::GpuSlot;
use kokewm_core::testkit::host_input::{self, HostInjector, HostInputError, InjectError};
use kokewm_core::testkit::input_codes::{BTN_LEFT, KEY_A, KEY_E, KEY_LEFTMETA, KEY_LEFTSHIFT};
use kokewm_core::testkit::sandbox::{Sandbox, SandboxDir};
use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use rustix::process::{PidfdFlags, pidfd_open, pidfd_send_signal};

use crate::deadline::{Deadline, output_within, poll};
use crate::kokewm::Sandboxed;

const LOCK_DIR_VAR: &str = "KOKEWM_LOCK_DIR";
const POLL: Duration = Duration::from_millis(100);
/// How long another e2e run may hold the e2e lock.
const LOCK_TIMEOUT: Duration = Duration::from_secs(10 * 60);
/// How long the whole start may take: the bus socket, sway's sockets and sway's first
/// `swaymsg` answer, one after the other.
const START_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a process may take to end after SIGTERM, and killed processes to be gone.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `swaymsg`, `grim` and `gdbus` may take.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// `sun_path` is 108 bytes; sway's IPC socket `sway-ipc.<uid>.<pid>.sock` takes up to 33
/// more bytes after the runtime directory.
const MAX_RUNTIME_DIR_LEN: usize = 108 - 1 - 33;

/// kokewm's `[animations]` in the e2e sessions: nothing animates (m4-plan E1–E4) and no
/// window wobbles as it is moved (`[effects.wobbly]`, E5), so that their oracles (frame
/// counts, pacing, pixels) see each change at its end. A test of the animations writes its
/// own configuration (`nested_effects`, `nested_wobbly`).
macro_rules! still_animations {
    () => {
        "\n[animations]\nopen = \"none\"\nclose = \"none\"\nminimize = \"none\"\n\
         group_switch = \"none\"\nlayer_fade = \"none\"\nstartup = \"none\"\n\
         \n[effects.wobbly]\nenabled = false\n"
    };
}
pub(crate) use still_animations;

/// kokewm's configuration in a session where a test gives none (`--config-dir`): the input
/// method off, as kokewm would start fcitx5 in each session otherwise (M2 I5), and nothing
/// animated; a test of the input method gives its own.
const KOKEWM_CONFIG: &str = concat!("[ime]\nenabled = false\n", still_animations!());

/// [`still_animations!`] as a constant, for the tests that write kokewm's configuration.
pub(crate) const STILL_ANIMATIONS: &str = still_animations!();

/// The session bus: the policy of the standard session bus (`session.conf`), and by default
/// no service directories, so that nothing of the desktop (portals, gvfs) is activated in
/// the session. `ADDRESS` is replaced by the bus address and `SERVICEDIRS` by the service
/// directory of the test's services ([`bus_config`]).
const BUS_CONFIG: &str = r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>ADDRESS</listen>
  <auth>EXTERNAL</auth>
SERVICEDIRS  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
"#;

/// The directory of the test's own D-Bus services, under the sandbox's `XDG_DATA_HOME`.
const SERVICES_DIR: &str = "kokewm-test-services";

/// The session bus's configuration (`BUS_CONFIG`) at `address`, activating the services of
/// `own` (a directory in the sandbox), when given.
fn bus_config(address: &str, own: Option<&Path>) -> String {
    let dirs = own
        .map(|own| format!("  <servicedir>{}</servicedir>\n", own.display()))
        .unwrap_or_default();
    BUS_CONFIG
        .replace("ADDRESS", address)
        .replace("SERVICEDIRS", &dirs)
}

/// The name of sway's one output.
pub(crate) const OUTPUT: &str = "HEADLESS-1";

/// Distinguishes the sessions of one test process.
static SESSIONS: AtomicU32 = AtomicU32::new(0);

/// The renderer of the headless sway host (`WLR_RENDERER`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostRenderer {
    /// `gles2`, the default: the same iris GL as the user's Wayfire.
    Gles2,
    /// `vulkan`.
    Vulkan,
}

impl HostRenderer {
    /// Both renderers.
    pub(crate) const ALL: [Self; 2] = [Self::Gles2, Self::Vulkan];

    fn wlr_renderer(self) -> &'static str {
        match self {
            Self::Gles2 => "gles2",
            Self::Vulkan => "vulkan",
        }
    }
}

/// A running headless sway with its session bus. Holds the e2e lock and a GPU slot;
/// dropping it ends every process of the session and removes the sandbox.
#[derive(Debug)]
pub(crate) struct HeadlessSway {
    runtime_dir: PathBuf,
    socket: String,
    ipc_socket: PathBuf,
    /// The layout's logical size (the one output's).
    layout: (u32, u32),
    /// The virtual pointer and keyboard, once added.
    input: Option<HostInjector>,
    sway: Option<Child>,
    bus: Option<Child>,
    /// Where Drop copies the session's logs.
    keep_logs: Option<PathBuf>,
    /// Removed after the session's processes have ended, while the locks are still held.
    sandbox: Sandbox,
    _gpu: GpuSlot,
    _e2e_lock: File,
}

impl HeadlessSway {
    /// Takes `$KOKEWM_LOCK_DIR/e2e.lock` and a GPU slot, then starts a session bus and sway
    /// with one `width`x`height` output at `scale`, and waits until it answers `swaymsg`.
    ///
    /// # Panics
    /// If `KOKEWM_LOCK_DIR` is unset (run e2e through `scripts/check-gpu.sh`), a lock stays
    /// taken for 10 minutes, or the bus and sway do not come up (sway's first `swaymsg`
    /// answer included) within 10 s.
    pub(crate) fn start(renderer: HostRenderer, width: u32, height: u32, scale: f64) -> Self {
        Self::start_with_services(renderer, width, height, scale, &[])
    }

    /// [`Self::start`], with a session bus that activates `services` (m3-plan 6.2): each
    /// `(name, command line)` a `.service` file in a directory of the sandbox, the bus's only
    /// service directory.
    ///
    /// # Panics
    /// As [`Self::start`].
    pub(crate) fn start_with_services(
        renderer: HostRenderer,
        width: u32,
        height: u32,
        scale: f64,
        services: &[(String, String)],
    ) -> Self {
        let e2e_lock = take_e2e_lock();
        let gpu = GpuSlot::acquire();
        let sandbox = new_sandbox();
        let logical = |px: u32| (f64::from(px) / scale).round() as u32;
        let mut session = Self {
            runtime_dir: sandbox.dir(SandboxDir::Runtime),
            socket: String::new(),
            ipc_socket: PathBuf::new(),
            layout: (logical(width), logical(height)),
            input: None,
            sway: None,
            bus: None,
            keep_logs: None,
            sandbox,
            _gpu: gpu,
            _e2e_lock: e2e_lock,
        };
        let startup = Startup::within(START_TIMEOUT);
        session.start_bus(&startup, services);
        session.start_sway(&startup, renderer, width, height, scale);
        session.wait_for_ipc(&startup);
        session
    }

    /// The session's sandbox: a test starts its other daemons there (`testkit::daemons`).
    pub(crate) fn sandbox(&self) -> &Sandbox {
        &self.sandbox
    }

    /// The runtime directory (`XDG_RUNTIME_DIR` of the session).
    pub(crate) fn runtime_dir(&self) -> &Path {
        &self.runtime_dir
    }

    /// The Wayland socket name of sway.
    pub(crate) fn socket(&self) -> &str {
        &self.socket
    }

    /// The sandbox's directory `dir` (HOME or an XDG base directory of the session).
    pub(crate) fn dir(&self, dir: SandboxDir) -> PathBuf {
        self.sandbox.dir(dir)
    }

    /// Checks that `command` runs in the session's sandbox ([`Sandbox::check`]): what a test
    /// starts that may start the services of a desktop (fcitx5) must.
    ///
    /// # Panics
    /// If it does not.
    pub(crate) fn assert_in_sandbox(&self, command: &Command) {
        if let Err(e) = self.sandbox.check(command) {
            panic!("{e}");
        }
    }

    /// The pid of sway, the process that listens on its sockets.
    ///
    /// # Panics
    /// After [`Self::kill_sway`].
    pub(crate) fn sway_pid(&self) -> u32 {
        self.sway.as_ref().expect("sway runs").id()
    }

    /// Creates the session's virtual pointer and keyboard (one of each per session, so that
    /// the keymap clients see never changes), through the injection guard. A test that needs
    /// input creates them before kokewm starts, or later to test devices that come late.
    ///
    /// # Panics
    /// If they exist already, or the injector cannot reach this sway.
    pub(crate) fn add_input_devices(&mut self) {
        assert!(self.input.is_none(), "the session has its input devices");
        let socket = self.runtime_dir.join(&self.socket);
        let injector =
            HostInjector::connect(&socket, &self.runtime_dir, self.sway_pid(), self.layout)
                .unwrap_or_else(|e| panic!("cannot add the virtual input devices: {e:?}"));
        self.input = Some(injector);
    }

    /// The virtual pointer and keyboard; positions are in the layout's logical coordinates.
    ///
    /// # Panics
    /// Before [`Self::add_input_devices`].
    pub(crate) fn input(&mut self) -> &mut HostInjector {
        self.input
            .as_mut()
            .expect("the session's input devices were added")
    }

    /// Makes Drop copy the session's logs (`sway.log`, `dbus.log`) to `dir`.
    pub(crate) fn keep_logs_in(&mut self, dir: &Path) {
        self.keep_logs = Some(dir.to_owned());
    }

    /// Kills sway with SIGKILL, as a crash would, and reaps it; the session bus stays.
    pub(crate) fn kill_sway(&mut self) {
        if let Some(mut sway) = self.sway.take() {
            let group = Pid::from_raw(i32::try_from(sway.id()).expect("a pid fits in i32"));
            let _ = killpg(group, Signal::SIGKILL);
            let _ = sway.wait();
        }
    }

    /// The process groups of sway and the bus (each leads its own).
    fn process_groups(&self) -> Vec<Pid> {
        [&self.sway, &self.bus]
            .into_iter()
            .flatten()
            .map(|child| Pid::from_raw(i32::try_from(child.id()).expect("a pid fits in i32")))
            .collect()
    }

    /// A command that runs inside the session: a cleared environment with only the
    /// sandbox's (`HOME` and the XDG base directories in the sandbox, its session bus, and
    /// `PATH`), sway's `WAYLAND_DISPLAY` and `SWAYSOCK`.
    pub(crate) fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut command = self.sandbox.command(program);
        command
            .env("WAYLAND_DISPLAY", &self.socket)
            .env("SWAYSOCK", &self.ipc_socket)
            .stdin(Stdio::null());
        command
    }

    /// Runs `swaymsg` with `args` and returns its standard output.
    ///
    /// # Panics
    /// If `swaymsg` fails or takes longer than 10 s.
    pub(crate) fn swaymsg(&self, args: &[&str]) -> String {
        self.try_swaymsg(args).unwrap_or_else(|e| panic!("{e}"))
    }

    /// Runs `swaymsg` with `args` and returns its standard output, or why it failed or took
    /// longer than 10 s.
    pub(crate) fn try_swaymsg(&self, args: &[&str]) -> Result<String, String> {
        let out = output_within(self.command("swaymsg").args(args), COMMAND_TIMEOUT)
            .map_err(|e| format!("swaymsg {args:?}: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "swaymsg {args:?} failed ({}): {}",
                out.status,
                String::from_utf8_lossy(&out.stderr)
            ));
        }
        String::from_utf8(out.stdout).map_err(|_| format!("swaymsg {args:?} printed no UTF-8"))
    }

    /// Captures the screen with `grim -t ppm -`.
    ///
    /// # Panics
    /// If `grim` fails or takes longer than 10 s.
    pub(crate) fn grim(&self) -> Vec<u8> {
        let out = output_within(
            self.command("grim").args(["-t", "ppm", "-"]),
            COMMAND_TIMEOUT,
        )
        .unwrap_or_else(|e| panic!("grim: {e}"));
        assert!(
            out.status.success(),
            "grim failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    }

    /// Starts `program` in its own process group with the session environment plus
    /// `env`, logging to `log` in the runtime directory.
    fn spawn_logged(
        &self,
        program: &str,
        args: &[&OsStr],
        env: &[(&str, &str)],
        log: &str,
    ) -> Child {
        let log = File::create(self.runtime_dir.join(log)).expect("a log file");
        self.sandbox
            .command(program)
            .args(args)
            .envs(env.iter().copied())
            .stdin(Stdio::null())
            .stdout(log.try_clone().expect("a second log handle"))
            .stderr(log)
            .process_group(0)
            .spawn()
            .unwrap_or_else(|e| panic!("cannot start {program}: {e}"))
    }

    /// Starts the session bus with its own configuration ([`bus_config`]), activating
    /// `services`.
    fn start_bus(&mut self, startup: &Startup, services: &[(String, String)]) {
        let config = self.runtime_dir.join("bus.conf");
        let address = self.sandbox.bus_address();
        let address = address.to_str().expect("a UTF-8 runtime directory");
        let own = (!services.is_empty()).then(|| {
            let dir = self.sandbox.dir(SandboxDir::Data).join(SERVICES_DIR);
            fs::create_dir(&dir).expect("the services' directory");
            for (name, exec) in services {
                fs::write(
                    dir.join(format!("{name}.service")),
                    format!("[D-BUS Service]\nName={name}\nExec={exec}\n"),
                )
                .expect("a service file");
            }
            dir
        });
        fs::write(&config, bus_config(address, own.as_deref())).expect("the bus config is written");
        let mut config_arg = OsString::from("--config-file=");
        config_arg.push(&config);
        let args = [config_arg.as_os_str(), OsStr::new("--nofork")];
        self.bus = Some(self.spawn_logged("dbus-daemon", &args, &[], "dbus.log"));
        let bus = self.runtime_dir.join("bus");
        self.wait_for(startup, "the session bus socket", |_| {
            bus.exists().then_some(())
        });
    }

    fn start_sway(
        &mut self,
        startup: &Startup,
        renderer: HostRenderer,
        width: u32,
        height: u32,
        scale: f64,
    ) {
        let config = self.runtime_dir.join("sway.cfg");
        fs::write(
            &config,
            format!(
                "output {OUTPUT} mode {width}x{height}@60Hz scale {scale}\n\
                 default_border none\n\
                 gaps inner 0\n\
                 swaybg_command -\n\
                 swaynag_command -\n\
                 xwayland disable\n"
            ),
        )
        .expect("the sway config is written");
        let env = [
            ("WLR_BACKENDS", "headless"),
            ("WLR_LIBINPUT_NO_DEVICES", "1"),
            ("WLR_RENDERER", renderer.wlr_renderer()),
            ("VK_LOADER_LAYERS_DISABLE", "~implicit~"),
        ];
        let args = [OsStr::new("-c"), config.as_os_str()];
        self.sway = Some(self.spawn_logged("sway", &args, &env, "sway.log"));

        let dir = self.runtime_dir.clone();
        let (socket, ipc_socket) = self.wait_for(startup, "sway's sockets", |_| {
            let names: Vec<String> = fs::read_dir(&dir)
                .ok()?
                .filter_map(|e| e.ok()?.file_name().into_string().ok())
                .collect();
            let socket = names
                .iter()
                .find(|n| n.starts_with("wayland-") && !n.ends_with(".lock"))?;
            let ipc = names.iter().find(|n| n.starts_with("sway-ipc."))?;
            Some((socket.clone(), dir.join(ipc)))
        });
        self.socket = socket;
        self.ipc_socket = ipc_socket;
    }

    /// Waits until sway answers `swaymsg`.
    fn wait_for_ipc(&mut self, startup: &Startup) {
        let mut probe = self.command("swaymsg");
        probe.args(["-t", "get_outputs"]);
        self.wait_for(startup, "swaymsg -t get_outputs", |deadline| {
            answers_by(&mut probe, deadline).then_some(())
        });
    }

    /// Waits for `what` as [`Startup::wait_for`] does, with sway and the bus as the session's
    /// processes; panics with the session logs when the wait fails.
    fn wait_for<T>(
        &mut self,
        startup: &Startup,
        what: &str,
        ready: impl FnMut(Deadline) -> Option<T>,
    ) -> T {
        let mut processes: Vec<(&'static str, &mut Child)> = [
            ("sway", self.sway.as_mut()),
            ("dbus-daemon", self.bus.as_mut()),
        ]
        .into_iter()
        .filter_map(|(name, child)| Some((name, child?)))
        .collect();
        match startup.wait_for(&mut processes, ready) {
            Ok(value) => value,
            Err(StartFailure::Exited { process, status }) => panic!(
                "{process} exited ({status}) while waiting for {what}\n{}",
                self.logs()
            ),
            Err(StartFailure::TimedOut) => panic!(
                "the session did not start within {START_TIMEOUT:?}: still waiting for {what}\n{}",
                self.logs()
            ),
        }
    }

    fn logs(&self) -> String {
        ["dbus.log", "sway.log"]
            .iter()
            .map(|name| {
                let text = fs::read_to_string(self.runtime_dir.join(name)).unwrap_or_default();
                format!("--- {name}\n{text}")
            })
            .collect()
    }
}

impl Sandboxed for HeadlessSway {
    fn command(&self, program: &OsStr) -> Command {
        HeadlessSway::command(self, program)
    }

    fn runtime_dir(&self) -> &Path {
        HeadlessSway::runtime_dir(self)
    }

    fn assert_in_sandbox(&self, command: &Command) {
        HeadlessSway::assert_in_sandbox(self, command);
    }
}

impl Drop for HeadlessSway {
    fn drop(&mut self) {
        for child in [self.sway.take(), self.bus.take()].into_iter().flatten() {
            end_process_group(child);
        }
        // What runs in groups of its own: kokewm's clients when kokewm could not end them.
        kill_session_processes(self.sandbox.root());
        if let Some(dir) = &self.keep_logs {
            for name in ["sway.log", "dbus.log"] {
                let _ = fs::copy(self.runtime_dir.join(name), dir.join(name));
            }
        }
    }
}

/// The start of a session: waits for its processes to come up, which share one deadline and
/// each end early when one of the processes exits.
#[derive(Debug)]
struct Startup {
    deadline: Deadline,
}

/// Why a start wait gave up.
#[derive(Debug, PartialEq, Eq)]
enum StartFailure {
    /// A session process exited.
    Exited {
        process: &'static str,
        status: ExitStatus,
    },
    /// The start's deadline passed.
    TimedOut,
}

impl Startup {
    /// A start that may take `timeout` from now, all its waits together.
    fn within(timeout: Duration) -> Self {
        Self {
            deadline: Deadline::after(timeout),
        }
    }

    /// Polls `ready` until it gives a value, and fails once one of `processes` has exited or
    /// the start's deadline has passed. `ready` gets the deadline, to bound what it runs.
    fn wait_for<T>(
        &self,
        processes: &mut [(&'static str, &mut Child)],
        mut ready: impl FnMut(Deadline) -> Option<T>,
    ) -> Result<T, StartFailure> {
        self.deadline
            .poll(POLL, || {
                if let Some(value) = ready(self.deadline) {
                    return Some(Ok(value));
                }
                processes
                    .iter_mut()
                    .find_map(|&mut (process, ref mut child)| {
                        let status = child.try_wait().ok()??;
                        Some(Err(StartFailure::Exited { process, status }))
                    })
            })
            .unwrap_or(Err(StartFailure::TimedOut))
    }
}

/// Whether sway answers `probe` (a `swaymsg` request) by `deadline`. The request gets only
/// the time left, so that a sway that accepts on its IPC socket but never answers cannot
/// stretch the start.
fn answers_by(probe: &mut Command, deadline: Deadline) -> bool {
    output_within(probe, deadline.remaining()).is_ok_and(|out| out.status.success())
}

/// Ends the process group led by `child`: SIGTERM, then SIGKILL after `STOP_TIMEOUT` (or
/// at once for what is left of the group when the leader ends first).
fn end_process_group(mut child: Child) {
    let group = Pid::from_raw(i32::try_from(child.id()).expect("a pid fits in i32"));
    let _ = killpg(group, Signal::SIGTERM);
    let ended = poll(STOP_TIMEOUT, POLL, || child.try_wait().ok().flatten());
    let _ = killpg(group, Signal::SIGKILL);
    if ended.is_none() {
        let _ = child.wait();
    }
}

/// Waits (up to `LOCK_TIMEOUT`) for the machine-wide e2e lock.
pub(crate) fn take_e2e_lock() -> File {
    let Some(dir) = std::env::var_os(LOCK_DIR_VAR) else {
        panic!("{LOCK_DIR_VAR} is not set: run e2e through scripts/check-gpu.sh");
    };
    let path = Path::new(&dir).join("e2e.lock");
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .unwrap_or_else(|e| panic!("cannot open {}: {e}", path.display()));
    let deadline = Deadline::after(LOCK_TIMEOUT);
    let mut waited = false;
    let locked = deadline.poll(POLL, || match file.try_lock() {
        Ok(()) => Some(Ok(())),
        Err(TryLockError::WouldBlock) => {
            waited = true;
            None
        }
        Err(TryLockError::Error(e)) => Some(Err(e)),
    });
    match locked {
        Some(Ok(())) => {
            if waited {
                let waited = LOCK_TIMEOUT.saturating_sub(deadline.remaining());
                eprintln!("HeadlessSway: waited {waited:?} for {}", path.display());
            }
            file
        }
        Some(Err(e)) => panic!("cannot lock {}: {e}", path.display()),
        None => panic!(
            "{} stayed taken for {LOCK_TIMEOUT:?}; other e2e runs are active",
            path.display()
        ),
    }
}

/// Creates the sandbox `target/e2e-rt/<pid>-<n>`, with kokewm's configuration of the
/// sessions ([`KOKEWM_CONFIG`]), after ending the sessions of dead test processes.
pub(crate) fn new_sandbox() -> Sandbox {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/e2e-rt");
    fs::create_dir_all(&base).expect("the e2e runtime base directory");
    let base = base.canonicalize().expect("the e2e runtime base directory");
    remove_stale_runtime_dirs(&base);
    let n = SESSIONS.fetch_add(1, Ordering::Relaxed);
    let root = base.join(format!("{}-{n}", std::process::id()));
    // What a process with this pid left: it is dead, and so are its sessions.
    let _ = fs::remove_dir_all(&root);
    let sandbox = Sandbox::create(&root).unwrap_or_else(|e| panic!("{e}"));
    let config = sandbox.dir(SandboxDir::Config).join("kokewm");
    fs::create_dir(&config).expect("kokewm's configuration directory");
    fs::write(config.join("config.toml"), KOKEWM_CONFIG).expect("kokewm's configuration");
    let runtime_dir = sandbox.dir(SandboxDir::Runtime);
    assert!(
        runtime_dir.as_os_str().len() <= MAX_RUNTIME_DIR_LEN,
        "{} is too long for sway's IPC socket path (sun_path is 108 bytes)",
        runtime_dir.display()
    );
    sandbox
}

/// Ends the sessions of dead test processes: kills what is left of each (a test process
/// killed before `Drop` leaves sway and the bus running) and removes its sandbox.
fn remove_stale_runtime_dirs(base: &Path) {
    let Ok(entries) = fs::read_dir(base) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|n| n.split_once('-'))
            .map(|(pid, _)| pid)
        else {
            continue;
        };
        if pid.parse::<u32>().is_ok() && !Path::new("/proc").join(pid).exists() {
            kill_session_processes(&entry.path());
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// A live process of a session, held by a pidfd opened before the environment that made it
/// a member was read: a signal through it reaches that process or none, never another that
/// took its number.
struct SessionMember {
    pid: Pid,
    pidfd: OwnedFd,
    vars: Vec<Vec<u8>>,
}

impl SessionMember {
    /// SIGKILLs the member: `false` when it had ended already, or could not be signalled
    /// (reported, not a panic: the cleanup runs in `Drop`, also while a test unwinds).
    fn kill(&self) -> bool {
        match pidfd_send_signal(&self.pidfd, rustix::process::Signal::KILL) {
            Ok(()) => true,
            Err(rustix::io::Errno::SRCH) => false,
            Err(e) => {
                eprintln!("cannot signal the session's process {}: {e}", self.pid);
                false
            }
        }
    }
}

/// The live processes started with `XDG_RUNTIME_DIR` in the session directory `dir` (every
/// process of a session has its sandbox's), with their environment. A zombie's environment
/// reads as empty, so ended processes are not members. A process whose environment names the
/// session is opened as a pidfd and its environment read again: a member is the process the
/// pidfd holds, or (its number taken meanwhile) one that is gone.
fn session_members(dir: &Path) -> Vec<SessionMember> {
    let mut var = b"XDG_RUNTIME_DIR=".to_vec();
    var.extend_from_slice(dir.as_os_str().as_bytes());
    let in_dir = |v: &[u8]| {
        v.strip_prefix(var.as_slice())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(b"/"))
    };
    let member_vars = |path: &Path| {
        let environ = fs::read(path.join("environ")).ok()?;
        let vars: Vec<Vec<u8>> = environ.split(|&b| b == 0).map(<[u8]>::to_vec).collect();
        vars.iter().any(|v| in_dir(v)).then_some(vars)
    };
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|e| {
            let pid: i32 = e.file_name().to_str()?.parse().ok()?;
            member_vars(&e.path())?;
            let pidfd = match pidfd_open(rustix::process::Pid::from_raw(pid)?, PidfdFlags::empty())
            {
                Ok(fd) => fd,
                Err(rustix::io::Errno::SRCH) => return None,
                Err(err) => {
                    eprintln!("cannot open a pidfd of the session's process {pid}: {err}");
                    return None;
                }
            };
            let vars = member_vars(&e.path())?;
            Some(SessionMember {
                pid: Pid::from_raw(pid),
                pidfd,
                vars,
            })
        })
        .collect()
}

/// Polls (up to `STOP_TIMEOUT`) until none of `groups` has a process left; returns those
/// that still have one then. The leaders are reaped, so a group that still exists has a
/// live member.
fn wait_for_groups_to_end(groups: &[Pid]) -> Vec<Pid> {
    let mut alive = Vec::new();
    poll(STOP_TIMEOUT, POLL, || {
        alive = groups
            .iter()
            .copied()
            .filter(|&g| killpg(g, None) != Err(Errno::ESRCH))
            .collect();
        alive.is_empty().then_some(())
    });
    alive
}

/// SIGKILLs the processes of the session in `dir`, and waits up to `STOP_TIMEOUT` for them
/// to end.
pub(crate) fn kill_session_processes(dir: &Path) {
    poll(STOP_TIMEOUT, POLL, || {
        let alive = session_members(dir);
        for member in &alive {
            member.kill();
        }
        alive.is_empty().then_some(())
    });
}

/// m3-plan 6.2: the session bus activates nothing by default, and given the test's
/// services, only those (from their directory in the sandbox): never the standard
/// directories, an included configuration, an activation helper or another user.
#[test]
fn the_session_bus_activates_only_what_the_test_asks_for() {
    let address = "unix:path=/t/run/bus";

    let none = bus_config(address, None);
    let own = bus_config(address, Some(Path::new("/t/data/kokewm-test-services")));

    assert!(
        none.contains("<listen>unix:path=/t/run/bus</listen>"),
        "{none}"
    );
    assert!(!none.contains("servicedir"), "{none}");
    assert!(
        own.contains("<servicedir>/t/data/kokewm-test-services</servicedir>"),
        "{own}"
    );
    for absent in [
        "standard_",
        "includedir",
        "<include",
        "servicehelper",
        "<user>",
    ] {
        assert!(!own.contains(absent), "{absent}: {own}");
    }
}

#[test]
fn stale_session_processes_are_killed() {
    let base = std::env::temp_dir().join(format!("kokewm-stale-rt-{}", std::process::id()));
    fs::create_dir_all(&base).expect("a base directory");
    let mut ended = Command::new("true").spawn().expect("true runs");
    ended.wait().expect("true ends");
    let stale = base.join(format!("{}-0", ended.id()));
    fs::create_dir(&stale).expect("a stale runtime directory");
    let mut leftover = Command::new("sleep")
        .arg("600")
        .env_clear()
        .env("XDG_RUNTIME_DIR", stale.join("run"))
        .spawn()
        .expect("sleep runs");

    remove_stale_runtime_dirs(&base);

    let status = poll(STOP_TIMEOUT, POLL, || {
        leftover.try_wait().expect("the leftover can be waited for")
    });
    if status.is_none() {
        let _ = leftover.kill();
        let _ = leftover.wait();
    }
    let _ = fs::remove_dir_all(&base);
    assert_eq!(
        status.and_then(|s| s.signal()),
        Some(Signal::SIGKILL as i32),
        "{status:?}"
    );
    assert!(!stale.exists());
}

/// A member is found through a pidfd opened before its environment is read, and signalled
/// through it (Codex's D3-01): one that ended and was reaped after it was found is gone, and
/// its number, which another process may have taken, is not signalled. A process whose
/// runtime directory only starts like the session's is no member.
#[test]
fn session_members_are_signalled_through_their_pidfds() {
    let dir = std::env::temp_dir().join(format!("kokewm-members-{}", std::process::id()));
    let sleep = |runtime_dir: &Path| {
        Command::new("sleep")
            .arg("600")
            .env_clear()
            .env("XDG_RUNTIME_DIR", runtime_dir)
            .spawn()
            .expect("sleep runs")
    };
    let mut member = sleep(&dir.join("run"));
    let mut other = sleep(Path::new(&format!("{}-other", dir.display())));

    let members = session_members(&dir);
    member.kill().expect("the member is killed");
    member.wait().expect("the member is reaped");
    let signalled: Vec<bool> = members.iter().map(SessionMember::kill).collect();
    let other_alive = other
        .try_wait()
        .expect("the other can be waited for")
        .is_none();
    let _ = other.kill();
    let _ = other.wait();

    let pids: Vec<u32> = members
        .iter()
        .map(|m| m.pid.as_raw().cast_unsigned())
        .collect();
    assert_eq!(
        pids,
        [member.id()],
        "only the session's process is a member"
    );
    assert_eq!(signalled, [false], "the member is gone");
    assert!(other_alive);
}

/// Every wait of a start counts against the same deadline: a later wait has only what the
/// earlier ones left.
#[test]
fn the_start_waits_share_one_deadline() {
    let startup = Startup::within(Duration::from_millis(200));
    let first = startup.wait_for(&mut [], |_| None::<()>);

    let bound = Deadline::after(Duration::from_millis(150));
    let second = startup.wait_for(&mut [], |_| None::<()>);

    assert_eq!(first, Err(StartFailure::TimedOut));
    assert_eq!(second, Err(StartFailure::TimedOut));
    assert!(!bound.passed(), "the second wait gave up at once");
}

/// A sway that accepts on its IPC socket but never answers fails the start at its deadline:
/// each `swaymsg` gets only the time left.
#[test]
fn a_sway_that_never_answers_fails_the_start_at_its_deadline() {
    let bound = Deadline::after(Duration::from_secs(5));
    let startup = Startup::within(Duration::from_millis(300));
    let mut never_answers = Command::new("sleep");
    never_answers.arg("30");

    let outcome = startup.wait_for(&mut [], |deadline| {
        answers_by(&mut never_answers, deadline).then_some(())
    });

    assert_eq!(outcome, Err(StartFailure::TimedOut));
    assert!(!bound.passed(), "the start ended at its deadline");
}

#[test]
fn a_start_wait_ends_when_a_session_process_exits() {
    let mut bus = Command::new("true").spawn().expect("true runs");
    let bound = Deadline::after(Duration::from_secs(5));
    let startup = Startup::within(Duration::from_secs(10));

    let outcome = startup.wait_for(&mut [("dbus-daemon", &mut bus)], |_| None::<()>);

    assert!(
        matches!(
            outcome,
            Err(StartFailure::Exited { process: "dbus-daemon", status }) if status.success()
        ),
        "{outcome:?}"
    );
    assert!(!bound.passed(), "the wait ended with the process");
}

#[test]
fn fixture_session_bus_works() {
    let session = HeadlessSway::start(HostRenderer::Gles2, 1920, 1080, 1.0);

    let out = session
        .command("gdbus")
        .args([
            "introspect",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
        ])
        .output()
        .expect("gdbus runs");
    let runtime_dir = session.runtime_dir().to_owned();
    let root = session.sandbox.root().to_owned();
    let groups = session.process_groups();
    // sway has file capabilities, so its environment is not readable: this sees the bus and
    // the processes the session starts.
    let members = session_members(&root);
    let own_display = format!("WAYLAND_DISPLAY={}", session.socket()).into_bytes();
    let leaked: Vec<String> = members
        .iter()
        .flat_map(|m| &m.vars)
        .filter(|v| {
            v.starts_with(b"DISPLAY=") || (v.starts_with(b"WAYLAND_DISPLAY=") && **v != own_display)
        })
        .map(|v| String::from_utf8_lossy(v).into_owned())
        .collect();
    // HOME and the XDG base directories of every member are the sandbox's.
    let outside: Vec<String> = members
        .iter()
        .flat_map(|m| &m.vars)
        .filter_map(|v| {
            let (name, value) = v.split_at(v.iter().position(|&b| b == b'=')?);
            let dir = SandboxDir::ALL.iter().any(|d| d.var().as_bytes() == name);
            let inside = Path::new(OsStr::from_bytes(&value[1..])).starts_with(&root);
            (dir && !inside).then(|| String::from_utf8_lossy(v).into_owned())
        })
        .collect();
    drop(session);
    let alive = wait_for_groups_to_end(&groups);

    assert!(
        out.status.success(),
        "gdbus failed ({}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("interface org.freedesktop.DBus "), "{text}");
    assert_eq!(groups.len(), 2, "sway and the bus run");
    assert!(!members.is_empty(), "the bus is a session process");
    assert!(
        leaked.is_empty(),
        "the desktop's displays reach the session: {leaked:?}"
    );
    assert!(
        outside.is_empty(),
        "session processes see directories outside the sandbox: {outside:?}"
    );
    assert!(
        alive.is_empty(),
        "session process groups outlive the fixture: {alive:?}"
    );
    assert!(!runtime_dir.exists(), "the runtime directory is removed");
    assert!(!root.exists(), "the sandbox is removed");
}

/// The guard in front of input injection (`testkit::host_input`) lets a test reach this
/// session's sway, which listens on its socket itself, and refuses the same socket when
/// another pid is named as the host.
#[test]
fn fixture_host_input_guard_accepts_only_this_sway() {
    let session = HeadlessSway::start(HostRenderer::Gles2, 640, 480, 1.0);
    let socket = session.runtime_dir().join(session.socket());

    let accepted = host_input::connect(&socket, session.runtime_dir(), session.sway_pid());
    let refused = host_input::connect(&socket, session.runtime_dir(), session.sway_pid() + 1);

    assert!(accepted.is_ok(), "{accepted:?}");
    assert!(
        matches!(refused, Err(HostInputError::ForeignHost { .. })),
        "{refused:?}"
    );
}

/// The injector's virtual pointer and keyboard join sway's seat (spike X1, finding 1), take
/// what the injector sends without a protocol error (the keymap goes first), and leave and
/// come back.
#[test]
fn fixture_input_devices_join_the_seat() {
    let mut session = HeadlessSway::start(HostRenderer::Gles2, 640, 480, 1.0);
    let capabilities = |session: &HeadlessSway| {
        let seats: String = session
            .swaymsg(&["-r", "-t", "get_seats"])
            .split_whitespace()
            .collect();
        seats
            .split_once(r#""capabilities":"#)
            .and_then(|(_, rest)| rest.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|n| n.parse::<u32>().ok())
    };
    assert_eq!(capabilities(&session), Some(0), "no devices yet");

    session.add_input_devices();
    let with_both = capabilities(&session);
    let input = session.input();
    input.type_text("Hi, sway!\n").expect("typed");
    input
        .key_combo(&[KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_E])
        .expect("a combination");
    input.click(320.0, 240.0).expect("a click");
    input.wheel(-1).expect("a wheel turn");
    input
        .drag(BTN_LEFT, (10.0, 10.0), (600.0, 400.0))
        .expect("a drag");
    input.remove_keyboard().expect("the keyboard goes");
    let refused = session.input().key(KEY_A, true);
    let pointer_only = capabilities(&session);
    session
        .input()
        .add_keyboard()
        .expect("the keyboard comes back");
    session.input().key_combo(&[KEY_A]).expect("a key");

    assert_eq!(with_both, Some(3), "a pointer and a keyboard");
    assert!(
        matches!(refused, Err(InjectError::NoDevice("keyboard"))),
        "{refused:?}"
    );
    assert_eq!(pointer_only, Some(1));
    assert_eq!(capabilities(&session), Some(3));
}

/// The desktop's D-Bus services (portals, gvfs) must not start in the session: they would
/// run with the user's real HOME and configuration.
#[test]
fn fixture_bus_activates_no_services() {
    let session = HeadlessSway::start(HostRenderer::Gles2, 640, 480, 1.0);

    let out = output_within(
        session.command("gdbus").args([
            "call",
            "--session",
            "--dest",
            "org.freedesktop.DBus",
            "--object-path",
            "/org/freedesktop/DBus",
            "--method",
            "org.freedesktop.DBus.ListActivatableNames",
        ]),
        COMMAND_TIMEOUT,
    )
    .expect("gdbus runs");

    assert!(
        out.status.success(),
        "gdbus failed ({}): {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "(['org.freedesktop.DBus'],)"
    );
}

/// Processes of the session in groups of their own (kokewm's `--run` clients) end with
/// the fixture, also when kokewm could not end them.
#[test]
fn fixture_drop_kills_the_session_processes_outside_its_groups() {
    let session = HeadlessSway::start(HostRenderer::Gles2, 640, 480, 1.0);
    let mut stray = session
        .command("sleep")
        .arg("600")
        .process_group(0)
        .spawn()
        .expect("sleep runs");

    drop(session);
    let status = poll(Duration::from_secs(15), POLL, || {
        stray
            .try_wait()
            .expect("the stray process can be waited for")
    });
    if status.is_none() {
        let _ = stray.kill();
        let _ = stray.wait();
    }

    assert_eq!(
        status.and_then(|s| s.signal()),
        Some(Signal::SIGKILL as i32),
        "{status:?}"
    );
}

#[test]
fn fixture_output_and_grim_follow_the_request() {
    let session = HeadlessSway::start(HostRenderer::Vulkan, 1280, 720, 1.5);

    let outputs: String = session
        .swaymsg(&["-r", "-t", "get_outputs"])
        .split_whitespace()
        .collect();
    let screen = session.grim();

    assert!(
        session.socket().starts_with("wayland-"),
        "{}",
        session.socket()
    );
    assert!(outputs.contains(r#""name":"HEADLESS-1""#), "{outputs}");
    assert!(outputs.contains(r#""scale":1.5,"#), "{outputs}");
    assert!(
        outputs.contains(r#""current_mode":{"width":1280,"height":720,"#),
        "{outputs}"
    );
    assert!(
        screen.starts_with(b"P6\n1280 720\n255\n"),
        "{:?}",
        &screen[..screen.len().min(20)]
    );
}

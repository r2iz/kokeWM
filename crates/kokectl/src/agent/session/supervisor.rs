// SPDX-License-Identifier: GPL-3.0-or-later
//! One session's process. It holds the session's directory, its kokeWM, its applications
//! and its two sockets, and ends them all together.
//!
//! The kokeWM gets its agent connections over a socket pair made here and inherited as its
//! standard input: nothing that is not its parent can hand it one, or make a kokeWM that
//! already runs accept any. When this process dies, whatever the reason, that channel closes,
//! which ends the kokeWM, and bubblewrap ends the applications.

use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::io::{self, BufRead as _, BufReader, Read as _, Write as _};
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use koke_ipc::{LineCodec, Request, Response, Value};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::{
    AddressFamily, SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketFlags, SocketType,
    sendmsg, socketpair, sockopt::socket_peercred,
};
use rustix::process::{Pid, PidfdFlags, Signal, getuid, kill_process, pidfd_open, setsid};

use crate::now;

use super::output_log::OutputLog;
use super::registry::{self, SessionDir, private_dir};
use super::{Backend, LINE, Result, SessionError, Spec, app_sandbox, object};

const DISPLAY: &str = "wayland-0";
/// How long the kokeWM may take to show its output.
const START: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_millis(20);
/// An application that lives this long, or ends well before, has started.
const LAUNCHED: Duration = Duration::from_millis(300);
/// A client of the control socket that does not send its request is let go.
const REQUEST: Duration = Duration::from_secs(1);
/// How long a session that is not owned lives with nobody connected.
const IDLE: Duration = Duration::from_secs(30 * 60);
/// From asking the kokeWM to end to killing it, and from there to killing its reaper.
const ENDING: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(12)];
/// As many as the kokeWM takes; it would leave another waiting for an answer.
const MAX_CONNECTIONS: usize = 16;
const MAX_APPS: usize = 16;
/// The logs of the latest launches are kept.
const APP_LOGS: u64 = 16;

/// The variables the session's kokeWM keeps of its caller's: how to find the GPU's driver.
const DRIVER_ENV: [&str; 3] = [
    "VK_DRIVER_FILES",
    "VK_ICD_FILENAMES",
    "VK_LOADER_LAYERS_DISABLE",
];

/// Its own processes only: no Xwayland, input method, logind or activation environment.
const CONFIG: &str = r#"[xwayland]
enabled = false
[ime]
enabled = false
[power]
logind = false
[session]
import_environment = false
[policy]
source = "none"
"#;

/// Starts a session, reports it on standard output, and holds it until it ends. False when it
/// did not start.
pub(super) fn run(spec: &Spec) -> bool {
    // Away from the terminal and the process group of whoever creates it.
    let _ = setsid();
    let mut session = match Session::start(spec) {
        Ok(session) => session,
        Err(e) => {
            println!("{}", e.reply());
            return false;
        }
    };
    println!("{}", session.describe());
    let closer = session.serve();
    // The files go before the answer: a closed session is not listed any more.
    drop(session);
    if let Some(mut closer) = closer {
        answer(&mut closer, &object([("ok", true.into())]));
    }
    true
}

struct Session {
    backend: Backend,
    owned: bool,
    agents: UnixListener,
    control: UnixListener,
    connections: Vec<OwnedFd>,
    apps: Vec<App>,
    launches: u64,
    // Fields drop in this order: the directory goes last.
    compositor: Compositor,
    dir: SessionDir,
}

struct App {
    child: Child,
    ended: OwnedFd,
}

/// What made the session's process wake.
struct Woken {
    owner: bool,
    compositor: bool,
    control: bool,
    agents: bool,
}

impl Session {
    fn start(spec: &Spec) -> Result<Self> {
        let dir = registry::create()?;
        let agents = listen(&dir.path.join(registry::AGENT))?;
        let control = listen(&dir.path.join(registry::CONTROL))?;
        let compositor = Compositor::start(spec, &dir.path)?;
        Ok(Self {
            backend: spec.backend,
            owned: spec.owned,
            agents,
            control,
            connections: Vec::new(),
            apps: Vec::new(),
            launches: 0,
            compositor,
            dir,
        })
    }

    fn describe(&self) -> Value {
        object([
            ("ok", true.into()),
            ("session", self.dir.id.to_string().into()),
            ("backend", self.backend.name().into()),
            ("state", "ready".into()),
            ("connections", self.connections.len().into()),
            (
                "agent_socket",
                self.dir
                    .path
                    .join(registry::AGENT)
                    .to_string_lossy()
                    .into_owned()
                    .into(),
            ),
        ])
    }

    /// Serves until the session ends; returns the client that asked for the end, if one did.
    fn serve(&mut self) -> Option<UnixStream> {
        let mut idle_since = now();
        loop {
            if !self.connections.is_empty() {
                idle_since = now();
            }
            let left = (!self.owned && self.connections.is_empty())
                .then(|| IDLE.saturating_sub(now().saturating_duration_since(idle_since)));
            if left.is_some_and(|left| left.is_zero()) {
                return None;
            }
            let woken = self.wait(left).ok()?;
            if woken.compositor || (woken.owner && owner_left()) {
                return None;
            }
            if woken.agents {
                self.admit();
            }
            if woken.control
                && let Some(closer) = self.control()
            {
                return Some(closer);
            }
        }
    }

    /// Waits for something to do, and forgets the connections and applications that ended.
    fn wait(&mut self, timeout: Option<Duration>) -> io::Result<Woken> {
        let stdin = io::stdin();
        let mut fds = vec![
            PollFd::new(&self.compositor.ended, PollFlags::IN),
            PollFd::new(&self.control, PollFlags::IN),
            PollFd::new(&self.agents, PollFlags::IN),
        ];
        let apps_from = fds.len();
        fds.extend(
            self.apps
                .iter()
                .map(|a| PollFd::new(&a.ended, PollFlags::IN)),
        );
        let connections_from = fds.len();
        // A hangup is reported unasked. Data is not this process's to look at.
        fds.extend(
            self.connections
                .iter()
                .map(|c| PollFd::new(c, PollFlags::empty())),
        );
        if self.owned {
            fds.push(PollFd::from_borrowed_fd(stdin.as_fd(), PollFlags::IN));
        }
        let timeout = timeout.map(|t| Timespec {
            tv_sec: t.as_secs() as i64 + 1,
            tv_nsec: 0,
        });
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
        let ready: Vec<bool> = fds.iter().map(|fd| !fd.revents().is_empty()).collect();
        drop(fds);
        let mut ended = ready[apps_from..].iter();
        self.apps
            .retain_mut(|app| !ended.next().is_some_and(|&e| e) || !has_ended(&mut app.child));
        let mut hung_up = ready[connections_from..].iter();
        self.connections
            .retain(|_| !hung_up.next().is_some_and(|&h| h));
        Ok(Woken {
            compositor: ready[0],
            control: ready[1],
            agents: ready[2],
            owner: self.owned && ready.last() == Some(&true),
        })
    }

    /// Hands a new agent connection to the kokeWM. What stays here only tells when it ends.
    fn admit(&mut self) {
        let Some(stream) = accept(&self.agents) else {
            return;
        };
        if self.connections.len() >= MAX_CONNECTIONS {
            return;
        }
        let Ok(kept) = stream.as_fd().try_clone_to_owned() else {
            return;
        };
        if self.compositor.hand(stream.as_fd()).is_ok() {
            self.connections.push(kept);
        }
    }

    /// Answers one request; returns its client when it is for the session to end.
    fn control(&mut self) -> Option<UnixStream> {
        let mut stream = accept(&self.control)?;
        stream.set_read_timeout(Some(REQUEST)).ok()?;
        stream.set_write_timeout(Some(REQUEST)).ok()?;
        let request = read_request(&stream)?;
        let reply = match request["op"].as_str() {
            Some("info") => self.describe(),
            Some("close") => return Some(stream),
            Some("launch") => self.launch(&request["argv"]).unwrap_or_else(|e| e.reply()),
            _ => SessionError::new("invalid_request", "unknown request").reply(),
        };
        answer(&mut stream, &reply);
        None
    }

    fn launch(&mut self, argv: &Value) -> Result<Value> {
        let argv: Vec<OsString> = argv
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| a.as_str().map(OsString::from))
            .collect::<Option<_>>()
            .filter(|argv: &Vec<_>| !argv.is_empty())
            .ok_or_else(|| SessionError::new("invalid_request", "launch needs a program"))?;
        if self.apps.len() >= MAX_APPS {
            return Err(SessionError::new(
                "limit",
                format!("{MAX_APPS} applications are running already"),
            ));
        }
        let failed = |e: &dyn std::fmt::Display| SessionError::new("launch_failed", e);
        self.launches += 1;
        let log = |n: u64| self.dir.path.join(format!("app-{n}.log"));
        if let Some(old) = self.launches.checked_sub(APP_LOGS) {
            let _ = fs::remove_file(log(old));
        }
        let (log, output) = OutputLog::create(log(self.launches)).map_err(|e| failed(&e))?;
        let mut child = app_sandbox::command(&self.compositor.wayland, &argv)
            .stdin(Stdio::null())
            .stderr(output.try_clone().map_err(|e| failed(&e))?)
            .stdout(output)
            .spawn()
            .map_err(|e| failed(&format!("cannot run /usr/bin/bwrap: {e}")))?;
        let pid = child.id();
        let ended = match pidfd(&child) {
            Ok(ended) => ended,
            Err(e) => {
                kill(&mut child);
                return Err(failed(&e));
            }
        };
        let deadline = now() + LAUNCHED;
        while now() < deadline {
            match child.try_wait() {
                Ok(None) => sleep(TICK),
                Ok(Some(status)) if status.success() => break,
                Ok(Some(status)) => {
                    return Err(failed(&format!(
                        "the application ended ({status}): {}",
                        log.tail()
                    )));
                }
                Err(e) => return Err(failed(&e)),
            }
        }
        self.apps.push(App { child, ended });
        Ok(object([
            ("ok", true.into()),
            ("launch", self.launches.into()),
            ("pid", pid.into()),
            ("confinement", "bwrap".into()),
        ]))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for app in &mut self.apps {
            kill(&mut app.child);
        }
    }
}

/// The session's kokeWM, under kokeWM's reaper, which ends what it leaves behind.
struct Compositor {
    reaper: Child,
    ended: OwnedFd,
    /// Closed first when the session ends.
    channel: Option<OwnedFd>,
    wayland: PathBuf,
}

impl Compositor {
    fn start(spec: &Spec, dir: &Path) -> Result<Self> {
        // The one installed with this kokectl, never one found by name.
        let program = std::env::current_exe()
            .map_err(SessionError::start)?
            .with_file_name("kokewm");
        for name in ["run", "home", "config", "state", "cache"] {
            private_dir(&dir.join(name)).map_err(SessionError::start)?;
        }
        fs::write(dir.join("config/config.toml"), CONFIG).map_err(SessionError::start)?;
        let (log, output) =
            OutputLog::create(dir.join("kokewm.log")).map_err(SessionError::start)?;
        let (channel, theirs) = socketpair(
            AddressFamily::UNIX,
            SocketType::SEQPACKET,
            SocketFlags::CLOEXEC,
            None,
        )
        .map_err(SessionError::start)?;
        let mut command = Command::new(&program);
        command
            .arg("--reap-leftovers")
            .arg(dir.join("leftovers"))
            .arg("--")
            .arg(&program)
            .args(["--agent-session", "--backend", spec.backend.name()])
            .args(["--socket", DISPLAY]);
        for name in ["config", "state", "cache"] {
            command.arg(format!("--{name}-dir")).arg(dir.join(name));
        }
        let size = format!("{}x{}", spec.size.0, spec.size.1);
        match spec.backend {
            Backend::Headless => {
                command.args(["--outputs", &format!("{size}@60:{}", spec.scale)]);
            }
            Backend::Nested => {
                command.args(["--nested-size", &size, "--nested-scale", &spec.scale]);
            }
        }
        environment(&mut command, spec.backend, dir)?;
        let mut reaper = command
            .current_dir(dir)
            .stdin(theirs)
            .stderr(output.try_clone().map_err(SessionError::start)?)
            .stdout(output)
            .spawn()
            .map_err(|e| SessionError::start(format!("cannot run {}: {e}", program.display())))?;
        // It holds an end of the log's pipe.
        drop(command);
        let ended = pidfd(&reaper).map_err(|e| {
            kill(&mut reaper);
            SessionError::start(e)
        })?;
        let mut started = Self {
            reaper,
            ended,
            channel: Some(channel),
            wayland: dir.join("run").join(DISPLAY),
        };
        started
            .wait_until_ready(log.path(), &dir.join("run"))
            .map_err(|e| {
                SessionError::start(format!("the session's kokeWM {e}: {}", log.tail()))
            })?;
        Ok(started)
    }

    /// It listens, and its event loop answers.
    fn wait_until_ready(&mut self, log: &Path, run: &Path) -> std::result::Result<(), String> {
        let deadline = now() + START;
        let ready = format!("KOKEWM_READY socket={DISPLAY}");
        while !fs::read_to_string(log).is_ok_and(|log| log.lines().any(|line| line == ready)) {
            if has_ended(&mut self.reaper) {
                return Err("ended as it started".into());
            }
            if now() >= deadline {
                return Err("did not start in time".into());
            }
            sleep(TICK);
        }
        let ipc = koke_ipc::address::socket_path(Some(run.as_os_str()), DISPLAY.as_ref())
            .map_err(|e| e.to_string())?;
        let left = deadline.saturating_duration_since(now());
        match crate::client::ask(&ipc, &Request::Outputs, left.max(TICK)) {
            Ok(Response::Ok(_)) => Ok(()),
            Ok(Response::Error { message, .. }) => Err(format!("has no outputs ({message})")),
            Err(e) => Err(format!("does not answer ({e:#})")),
        }
    }

    fn hand(&self, stream: BorrowedFd<'_>) -> io::Result<()> {
        let Some(channel) = &self.channel else {
            return Err(io::ErrorKind::NotConnected.into());
        };
        let fds = [stream];
        let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut ancillary = SendAncillaryBuffer::new(&mut space);
        if !ancillary.push(SendAncillaryMessage::ScmRights(&fds)) {
            return Err(io::Error::other("no room for the connection"));
        }
        sendmsg(
            channel,
            &[io::IoSlice::new(&[0])],
            &mut ancillary,
            SendFlags::DONTWAIT | SendFlags::NOSIGNAL,
        )?;
        Ok(())
    }
}

impl Drop for Compositor {
    fn drop(&mut self) {
        self.channel = None;
        // The reaper passes TERM on, and kills the kokeWM on USR1.
        for (signal, patience) in [Signal::TERM, Signal::USR1].into_iter().zip(ENDING) {
            let deadline = now() + patience;
            if !has_ended(&mut self.reaper) {
                let _ = kill_process(Pid::from_child(&self.reaper), signal);
            }
            while now() < deadline {
                if has_ended(&mut self.reaper) {
                    return;
                }
                sleep(TICK);
            }
        }
        kill(&mut self.reaper);
    }
}

/// The whole environment of the session's kokeWM. Its buses are paths where nothing listens,
/// so that no service of the user's desktop is found or started.
fn environment(command: &mut Command, backend: Backend, dir: &Path) -> Result<()> {
    let run = dir.join("run");
    let absent = |name: &str| {
        let mut address = OsString::from("unix:path=");
        address.push(run.join(name));
        address
    };
    command
        .env_clear()
        .env("PATH", "/usr/bin")
        .env("LANG", "C.UTF-8")
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .env("XDG_STATE_HOME", dir.join("state"))
        .env("XDG_CACHE_HOME", dir.join("cache"))
        .env("XDG_DATA_HOME", dir.join("home"))
        .env("DBUS_SESSION_BUS_ADDRESS", absent("no-bus"))
        .env("DBUS_SYSTEM_BUS_ADDRESS", absent("no-bus"))
        .env("PIPEWIRE_REMOTE", run.join("no-pipewire"))
        .env("KOKEWM_LOG", "warn")
        .env("XDG_RUNTIME_DIR", &run);
    for name in DRIVER_ENV {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    if backend == Backend::Nested {
        let display = std::env::var_os("WAYLAND_DISPLAY")
            .filter(|display| !display.is_empty())
            .ok_or_else(|| {
                SessionError::start("a nested session needs WAYLAND_DISPLAY, the desktop to be in")
            })?;
        let host = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap_or_default());
        // An absolute name stays as it is.
        command.env("WAYLAND_DISPLAY", host.join(display));
    }
    Ok(())
}

fn listen(path: &Path) -> Result<UnixListener> {
    (|| {
        let listener = UnixListener::bind(path)?;
        fs::set_permissions(path, Permissions::from_mode(0o600))?;
        listener.set_nonblocking(true)?;
        Ok::<_, io::Error>(listener)
    })()
    .map_err(|e| SessionError::start(format!("cannot listen on {}: {e}", path.display())))
}

/// A waiting connection of this user's.
fn accept(listener: &UnixListener) -> Option<UnixStream> {
    let (stream, _) = listener.accept().ok()?;
    let peer = socket_peercred(&stream).ok()?;
    (peer.uid == getuid()).then_some(stream)
}

fn read_request(stream: &UnixStream) -> Option<Value> {
    let mut line = Vec::new();
    BufReader::new(stream.take(LINE as u64))
        .read_until(b'\n', &mut line)
        .ok()?;
    let mut codec = LineCodec::new(LINE - 1);
    codec.push(&line);
    codec.next_value().ok()?
}

fn answer(stream: &mut UnixStream, reply: &Value) {
    if let Ok(line) = LineCodec::new(LINE - 1).encode(reply) {
        // The client may be gone; the session goes on, or ends, without it.
        let _ = stream.write_all(&line);
    }
}

/// Whether the owner let go of its end of standard input. What it writes is not used.
fn owner_left() -> bool {
    match io::stdin().lock().read(&mut [0; 512]) {
        Ok(0) => true,
        Ok(_) => false,
        Err(e) => !matches!(
            e.kind(),
            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
        ),
    }
}

fn pidfd(child: &Child) -> io::Result<OwnedFd> {
    Ok(pidfd_open(Pid::from_child(child), PidfdFlags::empty())?)
}

fn has_ended(child: &mut Child) -> bool {
    !matches!(child.try_wait(), Ok(None))
}

fn kill(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

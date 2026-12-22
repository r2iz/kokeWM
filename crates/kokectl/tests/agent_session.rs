// SPDX-License-Identifier: GPL-3.0-or-later
//! Dedicated sessions with a kokeWM that is a stand-in: this test's own program, run by the
//! script `kokewm` beside a copy of kokectl. The supervisor, its sockets and channel, and the
//! applications' bubblewrap are the real ones.

use std::fs;
use std::io::{BufRead as _, BufReader, IoSliceMut, Read as _, Write as _};
use std::mem::MaybeUninit;
use std::net::Shutdown;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::Duration;

use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, recvmsg};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};
use tempfile::TempDir;

const PATIENCE: Duration = Duration::from_secs(20);
const STAND_IN: &str = "KOKEWM_STAND_IN";

/// The stand-in, when the script runs it; nothing as a test.
#[test]
fn stand_in_kokewm() {
    if std::env::var_os(STAND_IN).is_none() {
        return;
    }
    let run = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    let _wayland = UnixListener::bind(run.join("wayland-0")).unwrap();
    let ipc = UnixListener::bind(run.join("kokewm-wayland-0.sock")).unwrap();
    thread::spawn(move || {
        for mut stream in ipc.incoming().map(Result::unwrap) {
            BufReader::new(&stream)
                .read_line(&mut String::new())
                .unwrap();
            stream.write_all(b"{\"ok\":[]}\n").unwrap();
        }
    });
    // After what libtest wrote on the line.
    println!("\nKOKEWM_READY socket=wayland-0");
    while let Some(mut stream) = handed_over() {
        thread::spawn(move || {
            let pid = rustix::net::sockopt::socket_peercred(&stream).unwrap().pid;
            let mut line = String::new();
            while BufReader::new(&stream).read_line(&mut line).unwrap() > 0 {
                // As kokeWM does with a line that is no request.
                if line.ends_with("bad\n") {
                    let _ = stream.shutdown(Shutdown::Both);
                    return;
                }
                writeln!(stream, "{}", json!({"peer": pid.as_raw_nonzero().get()})).unwrap();
            }
        });
    }
    std::process::exit(0);
}

/// The next connection from standard input, the channel; none when it is closed.
fn handed_over() -> Option<UnixStream> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut ancillary = RecvAncillaryBuffer::new(&mut space);
    let mut byte = [0];
    let received = recvmsg(
        std::io::stdin(),
        &mut [IoSliceMut::new(&mut byte)],
        &mut ancillary,
        RecvFlags::CMSG_CLOEXEC,
    )
    .unwrap();
    ancillary
        .drain()
        .find_map(|message| match message {
            RecvAncillaryMessage::ScmRights(mut fds) => fds.next(),
            _ => None,
        })
        .map(UnixStream::from)
        .filter(|_| received.bytes == 1)
}

/// A directory with kokectl, the stand-in and the caller's runtime directory.
struct Install {
    dir: TempDir,
    /// Holds a link to the runtime directory, short for the paths of the sockets in it to fit.
    short: TempDir,
}

impl Install {
    /// `script` runs before the stand-in, in its directory: the session's.
    fn new(script: &str) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("session-")
            .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
            .unwrap();
        let short = tempfile::Builder::new()
            .prefix("kas-")
            .tempdir_in("/tmp")
            .unwrap();
        // kokectl runs the kokewm beside it: a symlink would be resolved to the build's
        // directory. A copy's descriptor, open for writing, could leak into a process another
        // test starts meanwhile, and running the copy would fail (ETXTBSY).
        fs::hard_link(env!("CARGO_BIN_EXE_kokectl"), dir.path().join("kokectl")).unwrap();
        fs::create_dir(dir.path().join("rt")).unwrap();
        symlink(dir.path().join("rt"), short.path().join("rt")).unwrap();
        let test = std::env::current_exe().unwrap();
        let text = format!(
            "#!/bin/sh\n[ \"$1\" = --reap-leftovers ] && shift 3 && exec \"$@\"\n\
             printf '%s\\n' \"$@\" >args; env >env; echo $$ >pid\n{script}\n\
             {STAND_IN}=1 exec '{}' --exact stand_in_kokewm --nocapture\n",
            test.display()
        );
        let kokewm = dir.path().join("kokewm");
        // Written by a process of its own, for the same reason.
        let written = Command::new("/bin/sh")
            .args(["-c", "printf %s \"$1\" >\"$2\" && chmod 755 \"$2\"", "sh"])
            .arg(text)
            .arg(&kokewm)
            .status()
            .unwrap();
        assert!(written.success());
        Self { dir, short }
    }

    fn runtime(&self) -> PathBuf {
        self.short.path().join("rt")
    }

    fn sessions(&self) -> PathBuf {
        self.runtime().join("kokewm-agent-sessions")
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.dir.path().join("kokectl"));
        command
            .args(["agent", "session"])
            .args(args)
            .env_clear()
            .env("XDG_RUNTIME_DIR", self.runtime())
            .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/host-bus")
            .env("SSH_AUTH_SOCK", "/host-agent")
            .stdin(Stdio::null());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.run(args);
        serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|e| panic!("{args:?}: {e}: {}", String::from_utf8_lossy(&out.stderr)))
    }

    fn create(&self) -> String {
        let out = self.run(&["create", "--headless"]);
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    }

    fn file(&self, id: &str, name: &str) -> String {
        fs::read_to_string(self.sessions().join(id).join(name)).unwrap()
    }

    fn connections(&self, id: &str) -> Value {
        self.json(&["attach", id, "--json"])["connections"].clone()
    }
}

impl Drop for Install {
    fn drop(&mut self) {
        for session in fs::read_dir(self.sessions())
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Some(id) = session.file_name().to_str().filter(|id| id.len() == 32) {
                let _ = self.command(&["close", id]).output();
            }
        }
    }
}

#[track_caller]
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let tick = Duration::from_millis(20);
    for _ in 0..PATIENCE.as_millis() / tick.as_millis() {
        if done() {
            return;
        }
        thread::sleep(tick);
    }
    panic!("not in time: {what}");
}

fn running(pid: &str) -> bool {
    // A zombie waits for its new parent only.
    fs::read_to_string(format!("/proc/{}/stat", pid.trim()))
        .is_ok_and(|stat| !stat.rsplit(')').next().unwrap().starts_with(" Z"))
}

#[test]
fn a_session_is_created_listed_attached_to_and_closed() {
    let install = Install::new("");
    let id = install.create();
    let dir = install.sessions().join(&id);
    let socket = dir.join("agent.sock");
    let session = json!({"ok": true, "session": id, "backend": "headless", "state": "ready",
        "connections": 0, "agent_socket": socket});

    assert_eq!(install.json(&["attach", &id, "--json"]), session);
    assert_eq!(
        install.json(&["list", "--json"]),
        json!({"ok": true, "sessions": [session]})
    );
    let plain = install.run(&["attach", &id]);
    assert_eq!(plain.stdout, format!("{}\n", socket.display()).as_bytes());
    let table = String::from_utf8(install.run(&["list"]).stdout).unwrap();
    assert!(
        table.contains(&format!("{id}\theadless\tready\t0")),
        "{table}"
    );
    for socket in ["agent.sock", "control.sock"] {
        let mode = fs::metadata(dir.join(socket)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "{socket}");
    }

    let kokewm = install.file(&id, "pid");
    let closed = install.run(&["close", &id]);
    assert!(closed.status.success() && closed.stdout.is_empty());
    assert!(!dir.exists());
    assert!(!running(&kokewm));
    let gone = install.run(&["attach", &id, "--json"]);
    assert_eq!(gone.status.code(), Some(1));
    let gone: Value = serde_json::from_slice(&gone.stdout).unwrap();
    assert_eq!(gone["code"], "not_found");
    assert_eq!(install.json(&["list", "--json"])["sessions"], json!([]));
}

/// The kokeWM sees who connected, not the supervisor, and the supervisor sees them leave.
#[test]
fn a_connection_is_handed_to_the_kokewm_as_it_is() {
    let install = Install::new("");
    let id = install.create();
    let socket = install.sessions().join(&id).join("agent.sock");

    let mut stream = UnixStream::connect(&socket).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    stream.write_all(b"{}\n").unwrap();
    let mut answer = String::new();
    BufReader::new(&stream).read_line(&mut answer).unwrap();
    let answer: Value = serde_json::from_str(&answer).unwrap();

    assert_eq!(answer["peer"], std::process::id());
    assert_eq!(install.connections(&id), 1);
    drop(stream);
    until("the connection is counted out", || {
        install.connections(&id) == 0
    });
}

#[test]
fn the_kokewm_gets_its_own_world_and_the_channel_flag() {
    let install = Install::new("");
    let out = install.run(&[
        "create",
        "--headless",
        "--size",
        "640x480",
        "--scale",
        "1.5",
    ]);
    let id = String::from_utf8(out.stdout).unwrap().trim().to_owned();
    let dir = install.sessions().join(&id);

    let args = install.file(&id, "args");
    let args: Vec<_> = args.lines().collect();
    assert_eq!(args[..3], ["--agent-session", "--backend", "headless"]);
    assert_eq!(args[args.len() - 2..], ["--outputs", "640x480@60:1.5"]);
    let env = install.file(&id, "env");
    let run = dir.join("run");
    assert!(env.contains(&format!("XDG_RUNTIME_DIR={}\n", run.display())));
    assert!(env.contains(&format!("HOME={}/home\n", dir.display())));
    for host in ["host-bus", "host-agent", "WAYLAND_DISPLAY"] {
        assert!(!env.contains(host), "{host}: {env}");
    }
}

#[test]
fn a_nested_session_is_in_the_callers_desktop_or_fails() {
    let install = Install::new("");
    let create = ["create", "--nested", "--json"];
    let refused = install.json(&create);
    assert_eq!(refused["code"], "start_failed");
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("WAYLAND_DISPLAY")
    );

    let out = install
        .command(&create)
        .env("WAYLAND_DISPLAY", "wayland-7")
        .output()
        .unwrap();
    let made: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(made["backend"], "nested", "{made}");
    let env = install.file(made["session"].as_str().unwrap(), "env");
    let host = install.runtime().join("wayland-7");
    assert!(env.contains(&format!("WAYLAND_DISPLAY={}\n", host.display())));
}

#[test]
fn a_kokewm_that_does_not_start_leaves_nothing() {
    let install = Install::new("echo no device >&2; exit 3");
    let out = install.run(&["create", "--headless", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let failed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(failed["code"], "start_failed");
    assert!(failed["error"].as_str().unwrap().contains("no device"));
    let left: Vec<_> = fs::read_dir(install.sessions())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(left, ["lock"]);
}

#[test]
fn an_application_sees_its_sandbox_only() {
    let install = Install::new("");
    let id = install.create();
    let look = "echo home:$(ls -A ~); echo run:$(ls /run /run/kokewm-app); \
        echo top:$(ls /); echo net:$(tail -n +3 /proc/net/dev | cut -d: -f1); \
        echo shm:$(ls /dev/dri 2>&1); echo env:$(env)";
    let done = install.json(&["launch", &id, "--json", "--", "sh", "-c", look]);
    assert_eq!(done["ok"], true, "{done}");
    assert_eq!(done["confinement"], "bwrap");
    let seen = install.file(&id, "app-1.log");
    let line = |name: &str| {
        seen.lines()
            .find_map(|l| l.strip_prefix(name))
            .unwrap_or_else(|| panic!("{name}: {seen}"))
            .trim()
            .to_owned()
    };
    assert_eq!(line("home:"), "");
    assert_eq!(line("run:"), "/run: kokewm-app /run/kokewm-app: wayland-0");
    assert_eq!(line("net:"), "lo");
    assert!(line("shm:").contains("No such file"), "{seen}");
    for name in line("top:").split_whitespace() {
        let known = [
            "bin", "dev", "etc", "home", "lib", "lib64", "proc", "run", "sbin", "tmp", "usr",
        ];
        assert!(known.contains(&name), "/{name} is in the sandbox");
    }
    assert!(!line("env:").contains("host-"), "{seen}");
}

#[test]
fn a_launch_tells_whether_the_application_started() {
    let install = Install::new("");
    let id = install.create();
    for argv in [&["false"][..], &["no-such-program"]] {
        let failed = install.json(&[&["launch", &id, "--json", "--"], argv].concat());
        assert_eq!(failed["code"], "launch_failed", "{failed}");
    }
    let out = install.run(&["launch", &id, "--", "sleep", "600"]);
    let pid = String::from_utf8(out.stdout).unwrap();
    assert!(running(&pid));
    // The kokeWM tells a client's program by this link.
    assert!(fs::read_link(format!("/proc/{}/exe", pid.trim())).is_ok());

    assert!(install.run(&["close", &id]).status.success());
    assert!(!running(&pid), "an application outlives its session");
}

/// More times than there is room for connections: the supervisor's own copy of each neither
/// keeps it open nor in the count.
#[test]
fn a_connection_the_kokewm_ends_is_over_for_both() {
    let install = Install::new("");
    let id = install.create();
    let socket = install.sessions().join(&id).join("agent.sock");
    for _ in 0..17 {
        let mut stream = UnixStream::connect(&socket).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.write_all(b"bad\n").unwrap();
        assert_eq!(stream.read(&mut [0; 16]).unwrap(), 0);
    }
    until("the connections are counted out", || {
        install.connections(&id) == 0
    });
    let mut stream = UnixStream::connect(&socket).unwrap();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    stream.write_all(b"{}\n").unwrap();
    assert_ne!(stream.read(&mut [0; 16]).unwrap(), 0, "there is room");
}

/// What an application writes is kept in the user's runtime directory, which other sockets
/// need room in: only its start, and of the latest applications only.
#[test]
fn an_applications_output_is_kept_in_part_and_never_stops_it() {
    const KEPT: u64 = 64 * 1024;
    let install = Install::new("");
    let id = install.create();
    let log = |n: u32| install.sessions().join(&id).join(format!("app-{n}.log"));

    let write = "head -c 1048576 /dev/zero; ";
    let ended = install.json(&[
        "launch",
        &id,
        "--json",
        "--",
        "sh",
        "-c",
        &format!("{write} exit 3"),
    ]);
    assert_eq!(
        ended["code"], "launch_failed",
        "it wrote all of it: {ended}"
    );
    let out = install.run(&[
        "launch",
        &id,
        "--",
        "sh",
        "-c",
        &format!("{write} sleep 600"),
    ]);
    let pid = String::from_utf8(out.stdout).unwrap();
    for n in [1, 2] {
        until("the log's start is kept", || {
            fs::metadata(log(n)).unwrap().len() >= KEPT
        });
        assert_eq!(fs::metadata(log(n)).unwrap().len(), KEPT);
    }
    assert!(running(&pid));

    for _ in 0..16 {
        assert!(install.run(&["launch", &id, "--", "true"]).status.success());
    }
    assert!(!log(2).exists() && log(3).exists());
    assert!(install.run(&["close", &id]).status.success());
    assert!(!running(&pid));
}

#[test]
fn an_owned_session_ends_with_its_owner() {
    let install = Install::new("");
    let mut create: Child = install
        .command(&["create", "--headless", "--owned"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let owner = create.stdin.take().unwrap();
    let out = create.wait_with_output().unwrap();
    let id = String::from_utf8(out.stdout).unwrap().trim().to_owned();
    let kokewm = install.file(&id, "pid");
    assert_eq!(install.connections(&id), 0, "it outlives the create");

    drop(owner);
    until("the session ends", || {
        !install.sessions().join(&id).exists()
    });
    assert!(!running(&kokewm));
}

/// Nothing that runs depends on the supervisor's cleaning up.
#[test]
fn a_killed_supervisor_takes_its_session_along() {
    let install = Install::new("");
    let id = install.create();
    let dir = install.sessions().join(&id);
    let kokewm = install.file(&id, "pid");
    let app = install.json(&["launch", &id, "--json", "--", "sleep", "600"])["pid"].to_string();
    let supervisor = {
        let control = UnixStream::connect(dir.join("control.sock")).unwrap();
        rustix::net::sockopt::socket_peercred(&control).unwrap().pid
    };
    assert_ne!(
        supervisor,
        Pid::from_raw(std::process::id() as i32).unwrap()
    );

    kill_process(supervisor, Signal::KILL).unwrap();

    until("the kokeWM ends", || !running(&kokewm));
    until("the application ends", || !running(&app));
    assert_eq!(install.json(&["list", "--json"])["sessions"], json!([]));
    assert!(!dir.exists(), "the dead session's files are cleared");
}

/// A client that says nothing holds the session up for a moment only.
#[test]
fn a_silent_control_client_is_let_go() {
    let install = Install::new("");
    let id = install.create();
    let control = install.sessions().join(&id).join("control.sock");
    let _silent = UnixStream::connect(control).unwrap();
    assert_eq!(install.connections(&id), 0);
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The child process of the tests that start processes: this test binary run again as the
//! one ignored test [`test_child`], which acts as its environment says ([`Mode`]) and
//! writes what it saw to files in a directory of the test.

use std::ffi::OsString;
use std::io::Write as _;
use std::os::fd::AsFd as _;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use rustix::event::{PollFd, PollFlags};
use rustix::net::SocketFlags;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::fullscreen_shell::zv1::client::zwp_fullscreen_shell_v1::{
    self, ZwpFullscreenShellV1,
};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_manager_v2::ZwpInputMethodManagerV2;
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_v2::{
    self, ZwpInputMethodV2,
};

use crate::app::client::gated::GATED_INTERFACE;
use crate::app::launch;
use crate::app::policy::remote::POLICY_FD_ENV;

/// The variable that makes [`test_child`] act, and says how.
const MODE: &str = "KOKEWM_TEST_CHILD";
/// The variable naming the directory the child writes to.
const OUT: &str = "KOKEWM_TEST_CHILD_OUT";
const NAME: &str = "app::launch::test_child::test_child";
/// How long a lingering child's connection outlives it (from when it reported).
const LINGER: &str = "1";

/// What the child does.
#[derive(Copy, Clone, Debug)]
pub(crate) enum Mode {
    /// Writes its `WAYLAND_SOCKET`, its `KOKE_POLICY_FD` and the targets of its open fds to
    /// `fds`, and exits 0.
    ListFds,
    /// As [`ListFds`](Self::ListFds), with its soft open-file limit first (`soft=N`), to
    /// `open-files` (judgment-log 135).
    OpenFiles,
    /// Writes `exit` to a file named by its pid, and exits with this status.
    Exit(i32),
    /// Connects through `WAYLAND_SOCKET`, binds the gated global (`app::client::gated`) if
    /// it is listed, writes `bound` or `absent` to a file named by its pid, and runs until
    /// its connection or a signal ends it.
    Connect,
    /// As [`Connect`](Self::Connect), and before it reports, starts `sleep 1` in a process
    /// group of its own that holds the connection: the connection outlives the child.
    Linger,
    /// Writes `wait` to a file named by its pid, and runs until a signal ends it.
    Wait,
    /// Serves as the satellite would: accepts one connection on the first socket passed to
    /// it (`launch::passed_fd(0)`, its standard input with [`serve_argv`]), writes `served`
    /// to a file named by its pid, then `x` to the connection, and exits with this status.
    Serve(i32),
    /// Acts as fcitx5 does on its connection: connects through `WAYLAND_SOCKET`, creates an
    /// input method (input-method-v2) on the seat at once, and runs until its connection or
    /// a signal ends it. It writes, to a file named by its pid, a line for each event the
    /// input method receives (`activate`, `deactivate`, `done`, `unavailable`), and `im`
    /// once the input method was created (and, with `linger`, its connection is held). With
    /// `linger`, as [`Linger`](Self::Linger), its connection outlives it.
    InputMethod {
        /// The connection outlives the child.
        linger: bool,
    },
}

impl Mode {
    fn value(self) -> String {
        match self {
            Self::ListFds => "fds".into(),
            Self::OpenFiles => "open-files".into(),
            Self::Exit(code) => format!("exit {code}"),
            Self::Connect => "connect".into(),
            Self::Linger => "linger".into(),
            Self::Wait => "wait".into(),
            Self::Serve(code) => format!("serve {code}"),
            Self::InputMethod { linger: false } => "input-method".into(),
            Self::InputMethod { linger: true } => "input-method linger".into(),
        }
    }
}

/// The argv that runs the child, with its standard output (the test harness's report) sent
/// to /dev/null by the shell it then replaces.
pub(crate) fn argv() -> Vec<String> {
    argv_of(r#"exec "$0" "$@" > /dev/null"#)
}

/// The argv that runs the child as [`argv`] does, ignoring SIGTERM (the shell's `trap`,
/// which its `exec` keeps): only SIGKILL ends it.
pub(crate) fn stubborn_argv() -> Vec<String> {
    argv_of(r#"trap "" TERM; exec "$0" "$@" > /dev/null"#)
}

/// The argv that runs the child as [`Mode::Serve`]: as [`argv`], with the first socket
/// passed to it (`launch::passed_fd(0)`) as its standard input, which it borrows safely.
pub(crate) fn serve_argv() -> Vec<String> {
    argv_of(&format!(
        r#"exec "$0" "$@" > /dev/null <&{}"#,
        launch::passed_fd(0)
    ))
}

/// The argv that runs the child through the shell `script`, which execs `$0 "$@"`.
fn argv_of(script: &str) -> Vec<String> {
    let exe = std::env::current_exe().expect("the test binary's path");
    [
        "/bin/sh",
        "-c",
        script,
        &exe.to_string_lossy(),
        "--exact",
        NAME,
        "--ignored",
        "--test-threads=1",
    ]
    .map(String::from)
    .into()
}

/// The variables that make the child act as `mode` and write to `out`.
pub(crate) fn vars(mode: Mode, out: &Path) -> [(OsString, OsString); 2] {
    [(MODE.into(), mode.value().into()), (OUT.into(), out.into())]
}

/// What the child of pid `pid` wrote in `out`, if it did.
pub(crate) fn report(out: &Path, pid: i32) -> Option<String> {
    std::fs::read_to_string(out.join(pid.to_string())).ok()
}

#[derive(Default)]
struct Child {
    gated: Option<(u32, u32)>,
}

impl Dispatch<WlRegistry, ()> for Child {
    fn event(
        state: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = event
            && interface == GATED_INTERFACE
        {
            state.gated = Some((name, version));
        }
    }
}

impl Dispatch<ZwpFullscreenShellV1, ()> for Child {
    fn event(
        _: &mut Self,
        _: &ZwpFullscreenShellV1,
        _: zwp_fullscreen_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// The child: does nothing unless a test of this crate runs it with [`vars`].
#[test]
#[ignore = "run in a child process by the tests that start processes"]
fn test_child() {
    let Some(mode) = std::env::var(MODE).ok() else {
        return;
    };
    let out = PathBuf::from(std::env::var_os(OUT).expect("an output directory"));
    let pid = std::process::id();
    match mode.split_once(' ') {
        Some(("exit", code)) => {
            std::fs::write(out.join(pid.to_string()), "exit").unwrap();
            std::process::exit(code.parse().expect("an exit status"))
        }
        Some(("serve", code)) => serve(&out, pid, code.parse().expect("an exit status")),
        Some(("input-method", "linger")) => input_method(&out, pid, true),
        _ if mode == "input-method" => input_method(&out, pid, false),
        _ if mode == "fds" => std::fs::write(out.join("fds"), fds_report()).unwrap(),
        _ if mode == "open-files" => {
            let soft = rustix::process::getrlimit(rustix::process::Resource::Nofile).current;
            let soft = soft.map_or_else(|| "unlimited".to_owned(), |soft| soft.to_string());
            let report = format!("soft={soft}\n{}", fds_report());
            std::fs::write(out.join("open-files"), report).unwrap();
        }
        _ if mode == "wait" => {
            std::fs::write(out.join(pid.to_string()), "wait").unwrap();
            loop {
                std::thread::park();
            }
        }
        _ => connect(&out, pid, mode == "linger"),
    }
}

fn serve(out: &Path, pid: u32, code: i32) -> ! {
    let stdin = std::io::stdin();
    let socket = stdin.as_fd();
    let mut ready = [PollFd::new(&socket, PollFlags::IN)];
    rustix::event::poll(&mut ready, None).expect("a connection to serve");
    let connection =
        rustix::net::accept_with(socket, SocketFlags::CLOEXEC).expect("the connection");
    std::fs::write(out.join(pid.to_string()), "served").unwrap();
    rustix::io::write(&connection, b"x").expect("the answer");
    std::process::exit(code)
}

fn fds_report() -> String {
    let mut report = format!(
        "WAYLAND_SOCKET={}\nKOKE_POLICY_FD={}\n",
        std::env::var("WAYLAND_SOCKET").unwrap_or_default(),
        std::env::var(POLICY_FD_ENV).unwrap_or_default()
    );
    for entry in std::fs::read_dir("/proc/self/fd").unwrap() {
        let entry = entry.unwrap();
        if let Ok(target) = std::fs::read_link(entry.path()) {
            report += &format!(
                "{} {}\n",
                entry.file_name().to_string_lossy(),
                target.display()
            );
        }
    }
    report
}

fn connect(out: &Path, pid: u32, linger: bool) {
    // Never the WAYLAND_DISPLAY fallback of connect_to_env.
    assert!(
        std::env::var_os("WAYLAND_SOCKET").is_some(),
        "the child connects through its own socket only"
    );
    let connection = Connection::connect_to_env().unwrap();
    let mut queue = connection.new_event_queue();
    let qh = queue.handle();
    let registry = connection.display().get_registry(&qh, ());
    let mut child = Child::default();
    queue.roundtrip(&mut child).unwrap();
    let bound = child.gated.is_some();
    if let Some((name, version)) = child.gated {
        registry.bind::<ZwpFullscreenShellV1, _, _>(name, version, &qh, ());
        queue.roundtrip(&mut child).unwrap();
    }
    if linger {
        hold(&connection);
    }
    std::fs::write(
        out.join(pid.to_string()),
        if bound { "bound" } else { "absent" },
    )
    .unwrap();
    while queue.blocking_dispatch(&mut child).is_ok() {}
}

/// Starts `sleep` in a process group of its own that holds `connection`, which then
/// outlives this child by [`LINGER`] seconds (and is not ended with its group).
fn hold(connection: &Connection) {
    let held = connection.backend().poll_fd().try_clone_to_owned().unwrap();
    #[expect(
        clippy::zombie_processes,
        reason = "the holder outlives this child on purpose (init reaps it)"
    )]
    Command::new("sleep")
        .arg(LINGER)
        .stdin(Stdio::from(held))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .unwrap();
}

/// The input method child's globals, and the file it writes its lines to.
struct InputMethodChild {
    seat: Option<u32>,
    manager: Option<u32>,
    report: PathBuf,
}

impl InputMethodChild {
    /// Adds `line` to the report.
    fn report(&self, line: &str) {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.report)
            .unwrap();
        file.write_all(format!("{line}\n").as_bytes()).unwrap();
    }
}

impl Dispatch<WlRegistry, ()> for InputMethodChild {
    fn event(
        state: &mut Self,
        _: &WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
        {
            match interface.as_str() {
                "wl_seat" => state.seat = Some(name),
                "zwp_input_method_manager_v2" => state.manager = Some(name),
                _ => {}
            }
        }
    }
}

delegate_noop!(InputMethodChild: ignore WlSeat);
delegate_noop!(InputMethodChild: ignore ZwpInputMethodManagerV2);

impl Dispatch<ZwpInputMethodV2, ()> for InputMethodChild {
    fn event(
        state: &mut Self,
        _: &ZwpInputMethodV2,
        event: zwp_input_method_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let line = match event {
            zwp_input_method_v2::Event::Activate => "activate",
            zwp_input_method_v2::Event::Deactivate => "deactivate",
            zwp_input_method_v2::Event::Done => "done",
            zwp_input_method_v2::Event::Unavailable => "unavailable",
            _ => return,
        };
        state.report(line);
    }
}

fn input_method(out: &Path, pid: u32, linger: bool) {
    assert!(
        std::env::var_os("WAYLAND_SOCKET").is_some(),
        "the child connects through its own socket only"
    );
    let connection = Connection::connect_to_env().unwrap();
    let mut queue = connection.new_event_queue();
    let qh = queue.handle();
    let registry = connection.display().get_registry(&qh, ());
    let mut child = InputMethodChild {
        seat: None,
        manager: None,
        report: out.join(pid.to_string()),
    };
    queue.roundtrip(&mut child).unwrap();
    let (Some(seat), Some(manager)) = (child.seat, child.manager) else {
        panic!("the input method's globals are listed");
    };
    let seat = registry.bind::<WlSeat, _, _>(seat, 1, &qh, ());
    let manager = registry.bind::<ZwpInputMethodManagerV2, _, _>(manager, 1, &qh, ());
    let _input_method = manager.get_input_method(&seat, &qh, ());
    queue.roundtrip(&mut child).unwrap();
    if linger {
        hold(&connection);
    }
    child.report("im");
    while queue.blocking_dispatch(&mut child).is_ok() {}
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The IPC server on a real socket, in a fresh runtime directory under the workspace's
//! `target/`, driven by an event loop of its own on the test's thread; and the event
//! subscriptions on it, from a fixture's state (`events`).

mod events;
pub(in crate::app::ipc) mod stream;

use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::OwnedFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use calloop::EventLoop;
use koke_ipc::event::EventKind;
use koke_ipc::reply::{self, Census, Outputs, Version};
use koke_ipc::{LineCodec, PROTOCOL_VERSION, Request, Response, Value};
use rustix::net::{AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use rustix::process::{Uid, getuid};
use tempfile::TempDir;

use super::observe::observe;
use super::{IpcServer, IpcSetupError, IpcTarget};
use crate::app::State;
use crate::app::deferred::AppData;
use crate::app::output_change::{OutputChange, OutputChangeError, PowerChange};
use crate::app::services::RestartError;
use crate::app::shell::heads::served::{ShowsHeads, outputs_snapshot};
use crate::app::shell::heads::{HeadView, Snapshot};
use crate::app::supervisor::{ServiceId, SupervisorError};
use crate::output::configure::HeadId;
use crate::testkit::fixture::Fixture;

/// The display the tests' sockets are named after.
const DISPLAY: &str = "t-0";
/// Loop iterations an exchange may take.
const ROUNDS: usize = 50;

/// The loop data: the compositor answering, and how often it was asked.
struct Served {
    fixture: Fixture,
    answered: usize,
    /// The heads told beside the outputs' (ADR-041).
    mirrors: Vec<HeadView>,
}

/// The answers of a compositor whose backend changes no output and that runs no service.
impl AppData for Served {
    fn state_mut(&mut self) -> &mut State {
        self.fixture.state_mut()
    }
}

impl ShowsHeads for Served {
    fn heads_snapshot(&mut self) -> Snapshot {
        let outputs = outputs_snapshot(&self.fixture.state().outputs);
        Snapshot::new([outputs.heads(), &self.mirrors].concat())
    }
}

impl IpcTarget for Served {
    fn change_output(&mut self, _change: &OutputChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    fn power_outputs(&mut self, _change: &PowerChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
        Err(SupervisorError::Unknown(svc).into())
    }
}

fn answer(served: &mut Served, request: Request) -> Response {
    served.answered += 1;
    super::answer(served, request)
}

/// A fresh runtime directory under the workspace's `target/` (short, for `sun_path`).
fn runtime_dir() -> TempDir {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/ipc-tests");
    fs::create_dir_all(&base).expect("the base directory");
    let base = base.canonicalize().expect("an absolute base directory");
    tempfile::Builder::new()
        .prefix("rt-")
        .tempdir_in(base)
        .expect("a runtime directory")
}

/// Leaves a socket at `path` that nobody listens on, as a kokeWM that ended does: bound,
/// never listened on, and closed. Not a listener that was closed: the test process's other
/// tests start processes, and each child holds a copy of every fd of the process from its
/// fork until its exec (CLOEXEC or not), so a closed listener may still accept the probe's
/// connection for a moment (that made this test fail with `InUse` now and then).
fn stale_socket(path: &Path) {
    let socket = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )
    .expect("a socket");
    let address = SocketAddrUnix::new(path).expect("a socket address");
    rustix::net::bind(&socket, &address).expect("a socket nobody listens on");
}

/// A server for the user `uid` in `dir`, on a loop of its own.
fn serve(dir: &Path, uid: Uid) -> Result<(EventLoop<'static, Served>, IpcServer), IpcSetupError> {
    let event_loop = EventLoop::try_new().expect("an event loop");
    let server = IpcServer::listen(
        Some(dir.as_os_str()),
        OsStr::new(DISPLAY),
        uid,
        &event_loop.handle(),
        answer,
    )?;
    Ok((event_loop, server))
}

fn served(fixture: Fixture) -> Served {
    Served {
        fixture,
        answered: 0,
        mirrors: Vec::new(),
    }
}

/// Sends `request` on a new connection to `path` and pumps the loop until the answer comes,
/// or the server closes the connection (`None`).
fn ask(
    event_loop: &mut EventLoop<'static, Served>,
    served: &mut Served,
    path: &Path,
    request: &Request,
) -> Option<Response> {
    let mut client = UnixStream::connect(path).expect("the client connects");
    client.set_nonblocking(true).expect("a non-blocking client");
    client
        .write_all(&LineCodec::default().encode(request).unwrap())
        .expect("the request is sent");
    let mut codec = LineCodec::default();
    let mut buf = [0; 4096];
    for _ in 0..ROUNDS {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), served)
            .expect("the loop runs");
        let closed = loop {
            match client.read(&mut buf) {
                Ok(0) => break true,
                Ok(n) => codec.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break false,
                Err(e) if e.kind() == ErrorKind::ConnectionReset => break true,
                Err(e) => panic!("the client cannot read: {e}"),
            }
        };
        if let Some(response) = codec.next_value::<Response>().expect("an answer line") {
            return Some(response);
        }
        if closed {
            return None;
        }
    }
    panic!("no answer within {ROUNDS} rounds");
}

fn ok(response: Option<Response>) -> Value {
    match response {
        Some(Response::Ok(value)) => value,
        other => panic!("{other:?}"),
    }
}

/// ADR-041: a mirror's head is told at its source's place, where it shows no windows.
#[test]
fn a_mirror_is_observed_as_an_output_without_windows() {
    let mut served = served(Fixture::two_outputs().unwrap());
    let mut mirror = served.heads_snapshot().heads()[1].clone();
    mirror.id = HeadId(99);
    mirror.identity.connector = "mirror-1".into();
    served.mirrors.push(mirror);

    let observed = observe(&mut served, &[EventKind::Outputs].into());

    let outputs = observed.snapshot.outputs.expect("the outputs");
    let enabled = outputs.iter().map(|o| (o.name.as_str(), o.enabled));
    assert_eq!(
        enabled.collect::<Vec<_>>(),
        [
            ("fixture-1", true),
            ("fixture-2", true),
            ("mirror-1", false)
        ]
    );
    let mirror = &outputs[2];
    assert_eq!((mirror.mode, mirror.powered), (None, false));
    assert_eq!((mirror.x, mirror.width), (0, 0));
}

#[test]
fn version_outputs_and_the_census_go_over_the_socket() {
    let dir = runtime_dir();
    let (mut event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    assert_eq!(server.path(), dir.path().join("kokewm-t-0.sock"));
    let mut served = served(Fixture::two_outputs().unwrap());
    let path = server.path().to_owned();

    let version: Version = reply::decode(ok(ask(
        &mut event_loop,
        &mut served,
        &path,
        &Request::Version,
    )))
    .unwrap();
    let outputs: Outputs = reply::decode(ok(ask(
        &mut event_loop,
        &mut served,
        &path,
        &Request::Outputs,
    )))
    .unwrap();
    let census: Census = reply::decode(ok(ask(
        &mut event_loop,
        &mut served,
        &path,
        &Request::DebugCensus,
    )))
    .unwrap();

    assert_eq!(version.compositor, env!("CARGO_PKG_VERSION"));
    assert_eq!(version.protocol, PROTOCOL_VERSION);
    let names: Vec<&str> = outputs.outputs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(names, ["fixture-1", "fixture-2"]);
    let names: Vec<String> = served
        .fixture
        .census()
        .iter()
        .map(|(key, _)| key.name().to_owned())
        .collect();
    assert_eq!(
        census.kinds.iter().map(|k| &k.name).collect::<Vec<_>>(),
        names.iter().collect::<Vec<_>>()
    );
    assert_eq!(served.answered, 3);
}

#[test]
fn another_users_connection_is_closed_unanswered() {
    let dir = runtime_dir();
    let someone_else = Uid::from_raw(getuid().as_raw() + 1);
    let (mut event_loop, server) = serve(dir.path(), someone_else).expect("the server listens");
    let mut served = served(Fixture::new().unwrap());

    let response = ask(
        &mut event_loop,
        &mut served,
        server.path(),
        &Request::Version,
    );

    assert_eq!(response, None);
    assert_eq!(served.answered, 0);
}

#[test]
fn without_a_runtime_dir_there_is_no_socket() {
    let event_loop: EventLoop<'static, Served> = EventLoop::try_new().unwrap();
    let listen = |dir: Option<&OsStr>| {
        IpcServer::listen(
            dir,
            OsStr::new(DISPLAY),
            getuid(),
            &event_loop.handle(),
            answer,
        )
    };

    let missing = listen(None).expect_err("no runtime directory");
    assert!(matches!(missing, IpcSetupError::Address(_)), "{missing:?}");
    assert!(missing.to_string().contains("XDG_RUNTIME_DIR"), "{missing}");
    let relative = listen(Some(OsStr::new("run/user"))).expect_err("a relative directory");
    assert!(
        matches!(relative, IpcSetupError::Address(_)),
        "{relative:?}"
    );

    let dir = runtime_dir();
    let gone = dir.path().join("gone");
    let error = listen(Some(gone.as_os_str())).expect_err("a directory that is not there");
    assert!(matches!(error, IpcSetupError::Bind { .. }), "{error:?}");
    assert!(
        error.to_string().contains("gone/kokewm-t-0.sock"),
        "{error}"
    );
}

#[test]
fn a_stale_socket_is_taken_over() {
    let dir = runtime_dir();
    let path = dir.path().join("kokewm-t-0.sock");
    stale_socket(&path);
    assert!(path.exists());

    let (mut event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    let mut served = served(Fixture::new().unwrap());

    assert!(
        ask(
            &mut event_loop,
            &mut served,
            server.path(),
            &Request::Version
        )
        .is_some()
    );
}

#[test]
fn a_live_socket_or_another_file_is_left_alone() {
    let dir = runtime_dir();
    let path = dir.path().join("kokewm-t-0.sock");
    let live = UnixListener::bind(&path).expect("a live socket");

    let error = serve(dir.path(), getuid()).expect_err("another kokeWM answers");
    assert!(matches!(error, IpcSetupError::InUse(_)), "{error:?}");
    assert!(path.exists());
    drop(live);
    fs::remove_file(&path).unwrap();

    fs::write(&path, b"not a socket").unwrap();
    let error = serve(dir.path(), getuid()).expect_err("a file in the way");
    assert!(matches!(error, IpcSetupError::NotASocket(_)), "{error:?}");
    assert_eq!(fs::read(&path).unwrap(), b"not a socket");
}

#[test]
fn closing_removes_the_socket() {
    let dir = runtime_dir();
    let (event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    let path: PathBuf = server.path().to_owned();
    assert!(path.exists());

    server.close(&event_loop.handle());

    assert!(!path.exists());
    assert!(UnixStream::connect(&path).is_err());
}

/// A live socket at `path` whose listener takes no connections, its backlog full (a kokeWM
/// whose loop is stuck): the listener, and the connection that fills the backlog.
fn full_socket(path: &Path) -> (OwnedFd, UnixStream) {
    let listener = rustix::net::socket_with(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )
    .expect("a socket");
    let address = SocketAddrUnix::new(path).expect("a socket address");
    rustix::net::bind(&listener, &address).expect("the socket is bound");
    // A backlog of 0 is full with one connection waiting.
    rustix::net::listen(&listener, 0).expect("the socket listens");
    let waiting = UnixStream::connect(path).expect("a connection that fills the backlog");
    (listener, waiting)
}

#[test]
fn a_live_socket_that_takes_no_connections_is_left_alone() {
    let dir = runtime_dir();
    let path = dir.path().join("kokewm-t-0.sock");
    let (listener, waiting) = full_socket(&path);

    let (sender, probed) = mpsc::channel();
    let probe = thread::spawn({
        let path = path.clone();
        move || sender.send(super::remove_stale(&path).map_err(|e| format!("{e:?}")))
    });
    let probed = probed.recv_timeout(Duration::from_secs(5));
    let left = path.exists();
    // Wakes a probe that waits for room in the backlog.
    drop((listener, waiting));
    let _sent = probe.join().expect("the probe ran");

    assert!(
        matches!(&probed, Ok(Err(e)) if e.starts_with("InUse")),
        "{probed:?}"
    );
    assert!(left, "the live socket is left");
}

#[test]
fn closing_leaves_a_socket_that_replaced_ours() {
    let dir = runtime_dir();
    let (event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    let path = server.path().to_owned();
    fs::remove_file(&path).unwrap();
    let theirs = UnixListener::bind(&path).expect("another socket in its place");

    server.close(&event_loop.handle());

    assert!(path.exists(), "the socket that replaced ours is left");
    assert!(UnixStream::connect(&path).is_ok());
    drop(theirs);
}

/// A client that sends many requests at once has a budget's worth answered in each
/// iteration of the loop, and the rest in the next ones, though it sends nothing more. It
/// reads nothing until the end: its reads would wake the server's socket (room to write) and
/// hide a wake-up the server lost. So the answers are few and short enough that the server's
/// socket stays writable meanwhile (epoll tells a Unix socket writable while what it queued
/// is under a quarter of its send buffer). Their order is the connection's (its tests).
#[test]
fn a_client_that_pipelines_does_not_hold_the_loop() {
    let budget = super::CONNECTION_BUDGET.requests;
    let requests = 3 * budget + 1;
    let dir = runtime_dir();
    let (mut event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    let mut served = served(Fixture::new().unwrap());
    let version = super::answer(&mut served, Request::Version);
    let mut client = UnixStream::connect(server.path()).expect("the client connects");
    let line = LineCodec::default().encode(&Request::Version).unwrap();
    client
        .write_all(&line.repeat(requests))
        .expect("the requests are sent");

    for _ in 0..requests / budget + 5 {
        let before = served.answered;
        event_loop
            .dispatch(Some(Duration::ZERO), &mut served)
            .expect("the loop runs");
        let answered = served.answered - before;
        assert!(answered <= budget, "{answered} answers in one iteration");
    }

    assert_eq!(served.answered, requests);
    client.set_nonblocking(true).expect("a non-blocking client");
    let mut codec = LineCodec::default();
    let mut buf = [0; 4096];
    loop {
        match client.read(&mut buf) {
            Ok(0) => panic!("the server closed the connection"),
            Ok(n) => codec.push(&buf[..n]),
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) => panic!("the client cannot read: {e}"),
        }
    }
    let mut answers = Vec::new();
    while let Some(answer) = codec.next_value::<Response>().expect("an answer line") {
        answers.push(answer);
    }
    assert_eq!(answers.len(), requests);
    assert!(answers.iter().all(|a| *a == version), "{answers:?}");
}

/// A burst of connections is accepted a budget's worth in each iteration of the loop, the
/// rest in the next ones, though no other connection comes.
#[test]
fn a_burst_of_connections_is_accepted_over_iterations() {
    const CLIENTS: usize = 3 * super::ACCEPT_BUDGET + 1;
    let dir = runtime_dir();
    let (mut event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    let mut served = served(Fixture::new().unwrap());
    let request = LineCodec::default().encode(&Request::Version).unwrap();
    let _clients: Vec<UnixStream> = (0..CLIENTS)
        .map(|_| {
            let mut client = UnixStream::connect(server.path()).expect("the client connects");
            client.write_all(&request).expect("the request is sent");
            client
        })
        .collect();
    let mut dispatch = |served: &mut Served| {
        event_loop
            .dispatch(Some(Duration::ZERO), served)
            .expect("the loop runs");
    };

    // The first iteration accepts; the second serves what the first accepted.
    dispatch(&mut served);
    dispatch(&mut served);
    let served_first = served.answered;
    for _ in 0..ROUNDS {
        dispatch(&mut served);
    }

    assert!(
        served_first <= super::ACCEPT_BUDGET,
        "{served_first} connections accepted in one iteration"
    );
    assert_eq!(served.answered, CLIENTS);
}

/// Judgment-log 149.8 (plan D20, D17 [R16]): `screenshot_window` answers a ticket, or
/// `not_found` without such a window, `refused` while locked or with the spool unusable;
/// `screenshot_status` answers pending, then written once (then `not_found`), or `failed` with
/// why; an unknown ticket is `not_found`. A shot under way counts in the `capture` event and is
/// no session of `debug capture`.
#[test]
fn screenshot_requests_are_answered_with_tickets_and_statuses() {
    use std::collections::BTreeSet;

    use koke_ipc::ErrorCode;
    use koke_ipc::event::EventKind;

    use crate::app::screenshot::window_tests::{POLL, POLLS, draw, mapped, rig, step};
    use crate::testkit::fake_capture::FakeCaptureDrawer;

    let error = |response: Response| match response {
        Response::Error { code, message } => (code, message),
        other => panic!("an error: {other:?}"),
    };
    let ok = |response: Response| match response {
        Response::Ok(value) => value,
        other => panic!("an answer: {other:?}"),
    };
    let shoot = |window: Option<&str>| Request::ScreenshotWindow {
        window: window.map(str::to_owned),
        shadow: true,
    };
    let status = |ticket: &str| Request::ScreenshotStatus {
        ticket: ticket.to_owned(),
    };
    let (fixture, _base, spool) = rig(false);
    let mut served = served(fixture);
    assert_eq!(
        error(answer(&mut served, shoot(None))).0,
        ErrorCode::NotFound,
        "no window"
    );
    let (mut app, toplevel, _window) = mapped(&mut served.fixture);

    let ticket: reply::ScreenshotTicket =
        reply::decode(ok(answer(&mut served, shoot(None)))).unwrap();
    let pending: reply::ScreenshotStatus =
        reply::decode(ok(answer(&mut served, status(&ticket.ticket)))).unwrap();
    assert_eq!(pending, reply::ScreenshotStatus::Pending);
    let listed: reply::Captures =
        reply::decode(ok(answer(&mut served, Request::DebugCapture))).unwrap();
    assert!(listed.sessions.is_empty(), "no session: {listed:?}");
    let kinds = BTreeSet::from([EventKind::Capture]);
    let observed = super::observe::observe(&mut served, &kinds);
    let capture = observed.snapshot.capture.expect("the capture kind");
    assert_eq!((capture.active, capture.sessions), (true, 1));

    let mut drawer = FakeCaptureDrawer::new();
    let encodes = step(&mut served.fixture);
    draw(&mut drawer, encodes);
    let mut written = reply::ScreenshotStatus::Pending;
    for _ in 0..POLLS {
        served.fixture.state_mut().refresh_published();
        written = reply::decode(ok(answer(&mut served, status(&ticket.ticket)))).unwrap();
        if written != reply::ScreenshotStatus::Pending {
            break;
        }
        thread::sleep(POLL);
    }
    let path = spool.join(format!("{}.png", ticket.ticket));
    let reply::ScreenshotStatus::Written {
        path: told,
        width,
        height,
        scale,
        dressed,
        undressed,
        ready,
    } = written
    else {
        panic!("written: {written:?}");
    };
    assert_eq!(told, path.to_str().unwrap());
    assert_eq!((width, height, scale, ready), (64, 48, 1.0, true));
    assert_eq!(dressed, undressed.is_none(), "{undressed:?}");
    assert_eq!(
        error(answer(&mut served, status(&ticket.ticket))).0,
        ErrorCode::NotFound,
        "told once"
    );
    assert_eq!(
        error(answer(&mut served, status("shot-0123456789abcdef"))).0,
        ErrorCode::NotFound
    );
    assert_eq!(
        error(answer(&mut served, status("nonsense"))).0,
        ErrorCode::NotFound
    );

    let gone: reply::ScreenshotTicket =
        reply::decode(ok(answer(&mut served, shoot(None)))).unwrap();
    app.destroy_toplevel(toplevel).unwrap();
    served.fixture.settle(&mut [&mut app]).unwrap();
    let (code, why) = error(answer(&mut served, status(&gone.ticket)));
    assert_eq!(code, ErrorCode::Failed, "{why}");
    assert!(why.contains("went"), "{why}");

    let (_app, _toplevel, _window) = mapped(&mut served.fixture);
    let mut locker = served.fixture.connect().unwrap();
    locker.lock_session().unwrap();
    served.fixture.roundtrip(&mut locker).unwrap();
    let (code, why) = error(answer(&mut served, shoot(None)));
    assert_eq!(
        (code, why.as_str()),
        (ErrorCode::Refused, "the session is locked")
    );

    let (mut fixture, base, _spool) = rig(false);
    let file = base.path().join("a-file");
    fs::write(&file, b"").unwrap();
    fixture.state_mut().open_window_shot_spool(&file);
    let mut served = self::served(fixture);
    let (_app, _toplevel, _window) = mapped(&mut served.fixture);
    let (code, why) = error(answer(&mut served, shoot(None)));
    assert_eq!(code, ErrorCode::Refused, "{why}");
    assert!(why.contains("a-file"), "the spool named: {why}");
}

/// SHOT-A#10 (chapter 151): a garbage ticket or window identifier near the line limit is told
/// `not_found` on one line (the answer does not echo it, so it fits; an echo of one whose
/// characters JSON escapes would pass the limit and be told `failed`). Through the server: its
/// connection writes each answer as a line of at most `MAX_LINE`.
#[test]
fn a_garbage_ticket_near_max_line_is_not_found() {
    use koke_ipc::{ErrorCode, MAX_LINE};

    use crate::app::screenshot::window_tests::rig;

    let dir = runtime_dir();
    let (mut event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    let (fixture, _base, _spool) = rig(false);
    let mut served = served(fixture);
    let garbage = "\"".repeat(MAX_LINE * 2 / 7);
    let requests = [
        (
            "a ticket",
            Request::ScreenshotStatus {
                ticket: garbage.clone(),
            },
        ),
        (
            "a window",
            Request::ScreenshotWindow {
                window: Some(garbage),
                shadow: true,
            },
        ),
    ];
    for (case, request) in requests {
        let line = LineCodec::default().encode(&request).unwrap();
        assert!(
            line.len() < MAX_LINE,
            "{case}: the premise: the request fits"
        );
        let answer = ask_in_parts(&mut event_loop, &mut served, server.path(), &line);
        let Response::Error { code, message } = answer else {
            panic!("{case}: an error: {answer:?}");
        };
        assert_eq!(code, ErrorCode::NotFound, "{case}: {message:.80}");
        assert!(message.len() < 64, "{case}: {message:.80}");
    }
}

/// Sends `line` (a request longer than the socket takes at once) on a new connection to
/// `path`, as the socket takes it, pumping the loop meanwhile, until the answer comes.
fn ask_in_parts(
    event_loop: &mut EventLoop<'static, Served>,
    served: &mut Served,
    path: &Path,
    line: &[u8],
) -> Response {
    let mut client = UnixStream::connect(path).expect("the client connects");
    client.set_nonblocking(true).expect("a non-blocking client");
    let (mut sent, mut codec, mut buf) = (0, LineCodec::default(), [0; 4096]);
    for _ in 0..40 * ROUNDS {
        match client.write(&line[sent..]) {
            Ok(n) => sent += n,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {}
            Err(e) => panic!("the client cannot write: {e}"),
        }
        event_loop
            .dispatch(Some(Duration::from_millis(5)), served)
            .expect("the loop runs");
        loop {
            match client.read(&mut buf) {
                Ok(0) => panic!("the server closed the connection"),
                Ok(n) => codec.push(&buf[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => panic!("the client cannot read: {e}"),
            }
        }
        if let Some(response) = codec.next_value::<Response>().expect("an answer line") {
            return response;
        }
    }
    panic!("no answer ({sent} of {} bytes sent)", line.len());
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The event subscription of kokewm's IPC on a nested kokewm (m6-plan 4.7, I2, I3; 付録 C の
//! C-28): a subscriber of every kind gets a snapshot, then a window's map, focus and unmap,
//! and neither what it reads nor kokewm's log names the window's title, a marker; and
//! `kokectl events` (the kokectl of `KOKEWM_E2E_KOKECTL`, which check-gpu.sh builds) streams
//! the same, a snapshot too long for a line joined from its chunks.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use koke_ipc::event::{Event, Snapshot};
use koke_ipc::{EventStream, LineCodec, Received, Request, Value};
use kokewm_core::testkit::client::{ClientToplevel, ShmContents, TestClient};
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;

/// A title no subscriber and no log may name (m3-plan 3.51).
const MARKER: &str = "kokewm-e2e-title-marker-e7a3";

/// How long kokewm may take to tell the subscriber of a change.
const TIMEOUT: Duration = Duration::from_secs(10);

/// The subscriber's end: every line whole JSON, in a stream `EventStream` finds well-formed.
struct Subscriber {
    stream: UnixStream,
    codec: LineCodec,
    events: EventStream,
    bytes: Vec<u8>,
    received: Vec<Received>,
}

impl Subscriber {
    /// Subscribes to every kind on kokewm's IPC socket in `s`.
    fn connect(s: &NestedSession) -> Self {
        let path = koke_ipc::address::socket_path(
            Some(s.sway.runtime_dir().as_os_str()),
            s.kokewm.socket().as_ref(),
        )
        .expect("the IPC socket's path");
        let mut stream = UnixStream::connect(&path).expect("kokewm's IPC socket");
        stream
            .write_all(
                &LineCodec::default()
                    .encode(&Request::Subscribe { events: vec![] })
                    .expect("a request line"),
            )
            .expect("the subscription is sent");
        stream
            .set_read_timeout(Some(Duration::from_millis(50)))
            .expect("a read timeout");
        Self {
            stream,
            codec: LineCodec::default(),
            events: EventStream::default(),
            bytes: Vec::new(),
            received: Vec::new(),
        }
    }

    /// Reads until `done` holds of what it received, or panics after [`TIMEOUT`].
    fn wait(&mut self, what: &str, done: impl Fn(&[Received]) -> bool) {
        let mut buf = [0; 4096];
        let reached = poll(TIMEOUT, Duration::ZERO, || {
            match self.stream.read(&mut buf) {
                Ok(0) => panic!("kokewm closed the stream: {:?}", self.received),
                Ok(n) => {
                    self.codec.push(&buf[..n]);
                    self.bytes.extend_from_slice(&buf[..n]);
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(e) => panic!("the subscriber cannot read: {e}"),
            }
            while let Some(line) = self.codec.next_value::<Value>().expect("whole JSON lines") {
                if let Some(received) = self.events.push(line).expect("a well-formed stream") {
                    self.received.push(received);
                }
            }
            done(&self.received).then_some(())
        });
        assert!(reached.is_some(), "{what}: {:?}", self.received);
    }
}

fn event(received: &[Received], matches: impl Fn(&Event) -> bool) -> bool {
    received
        .iter()
        .any(|r| matches!(r, Received::Event { event, .. } if matches(event)))
}

/// Maps a window of `app` with `app_id` and `title`.
fn map(app: &mut TestClient, app_id: &str, title: &str) -> ClientToplevel {
    let toplevel = app.create_toplevel().expect("a toplevel");
    app.roundtrip_blocking().expect("a round trip");
    app.set_app_id(toplevel, app_id).expect("an app_id");
    app.set_title(toplevel, title).expect("a title");
    app.ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("mapped");
    app.roundtrip_blocking().expect("a round trip");
    toplevel
}

#[test]
fn nested_events_stream_no_title_in_logs() {
    let artifacts = Artifacts::new("nested_events_stream_no_title_in_logs");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);
    let mut subscriber = Subscriber::connect(&s);
    subscriber.wait("the snapshot", |r| {
        matches!(r.first(), Some(Received::Sync { snapshot, .. })
            if snapshot.outputs.as_ref().is_some_and(|o| o.len() == 1)
                && snapshot.toplevels.as_ref().is_some_and(Vec::is_empty))
    });

    let mut app = s.kokewm.connect();
    let window = map(&mut app, "foot", MARKER);
    subscriber.wait("the window and its focus", |r| {
        event(
            r,
            |e| matches!(e, Event::ToplevelAdded(t) if t.app_id == "foot"),
        ) && event(r, |e| matches!(e, Event::Focus(f) if f.toplevel.is_some()))
    });
    app.set_title(window, &format!("{MARKER}-2"))
        .expect("a new title");
    app.unmap(window).expect("unmapped");
    app.roundtrip_blocking().expect("a round trip");
    subscriber.wait("the window gone", |r| {
        event(r, |e| matches!(e, Event::ToplevelRemoved { .. }))
    });

    let read = String::from_utf8_lossy(&subscriber.bytes);
    assert!(!read.contains(MARKER), "a title reached the subscriber");
    let log = s.kokewm.log();
    assert!(!log.contains(MARKER), "a title in kokewm's log");
    drop(subscriber);
    drop(app);
    s.close_from_host();
}

/// The variable that names the kokectl under test (check-gpu.sh builds it with the subject).
const KOKECTL_VAR: &str = "KOKEWM_E2E_KOKECTL";
/// The windows of the long snapshot, and the length of each app_id: their snapshot (some
/// 1.2 MiB) is longer than a line (1 MiB), so kokewm sends it in chunks.
const MANY: usize = 320;
const LONG_APP_ID: usize = 3800;

/// `line`, a line kokectl printed, as JSON (of any length: a joined snapshot is longer than
/// kokewm's lines).
fn json(line: &str) -> Value {
    let mut codec = LineCodec::new(usize::MAX);
    codec.push(line.as_bytes());
    codec.push(b"\n");
    codec
        .next_value::<Value>()
        .ok()
        .flatten()
        .unwrap_or_else(|| panic!("kokectl printed no JSON line: {line:.200}"))
}

/// A `kokectl events` in the session, its lines as they come; killed if still running when
/// dropped.
struct KokectlEvents {
    child: Child,
    lines: Receiver<String>,
}

impl KokectlEvents {
    /// Starts `kokectl events` with `args` against `s`'s kokewm.
    fn start(s: &NestedSession, args: &[&str]) -> Self {
        let Some(bin) = std::env::var_os(KOKECTL_VAR) else {
            panic!("{KOKECTL_VAR} is not set: run e2e through scripts/check-gpu.sh");
        };
        let path = koke_ipc::address::socket_path(
            Some(s.sway.runtime_dir().as_os_str()),
            s.kokewm.socket().as_ref(),
        )
        .expect("the IPC socket's path");
        let mut command = s.sway.command(&bin);
        command
            .arg("events")
            .args(args)
            .env("KOKEWM_SOCKET", &path)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        s.sway.assert_in_sandbox(&command);
        let mut child = command.spawn().expect("kokectl starts");
        let out = child.stdout.take().expect("its output");
        let (sender, lines) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(out).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self { child, lines }
    }

    /// The lines until one that `done` holds of (included), or panics after [`TIMEOUT`].
    fn until(&self, what: &str, done: impl Fn(&Value) -> bool) -> Vec<String> {
        let mut read = Vec::new();
        let reached = poll(TIMEOUT, Duration::ZERO, || {
            while let Ok(line) = self.lines.recv_timeout(Duration::from_millis(50)) {
                let value = json(&line);
                let hit = done(&value);
                read.push(line);
                if hit {
                    return Some(());
                }
            }
            None
        });
        assert!(reached.is_some(), "{what}: {} lines read", read.len());
        read
    }

    /// Interrupts it (Ctrl-C) and waits for it to end: it ends by the signal.
    fn interrupt(mut self) {
        let pid = Pid::from_raw(i32::try_from(self.child.id()).expect("a pid"));
        kill(pid, Signal::SIGINT).expect("kokectl is interrupted");
        let ended = poll(TIMEOUT, Duration::from_millis(20), || {
            self.child.try_wait().expect("its status")
        });
        let status = ended.expect("kokectl ends once interrupted");
        assert_eq!(status.signal(), Some(Signal::SIGINT as i32), "{status:?}");
    }
}

impl Drop for KokectlEvents {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// m6-plan I3's e2e: `kokectl events` streams, without a timeout, a snapshot then each
/// change as kokewm sends them; a snapshot too long for one line comes in chunks, which
/// kokectl joins into one `sync` line (the `seq` of its last chunk); no title is printed.
#[test]
fn nested_events_kokectl_streams_and_joins_chunks() {
    let artifacts = Artifacts::new("nested_events_kokectl_streams_and_joins_chunks");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);
    let all = KokectlEvents::start(&s, &[]);
    let first = all.until("the snapshot", |v| v["event"] == "sync");
    assert_eq!(first.len(), 1, "{first:?}");
    let snapshot: Snapshot = koke_ipc::reply::decode(json(&first[0])).expect("a snapshot");
    assert_eq!(snapshot.outputs.map(|o| o.len()), Some(1));
    assert_eq!(snapshot.toplevels.map(|t| t.len()), Some(0));

    let mut app = s.kokewm.connect();
    let window = map(&mut app, "foot", MARKER);
    let mut read = all.until("the window", |v| {
        v["event"] == "toplevel_added" && v["app_id"] == "foot"
    });
    // More than kokectl's 10 s timeout of a request: the stream does not end.
    thread::sleep(Duration::from_secs(11));
    app.set_title(window, &format!("{MARKER}-2"))
        .expect("a new title");
    let long = |n: usize| format!("{n:04}-{}", "x".repeat(LONG_APP_ID));
    let many: Vec<_> = (0..MANY).map(|n| map(&mut app, &long(n), MARKER)).collect();
    assert_eq!(many.len(), MANY);
    read.extend(all.until("the windows", |v| {
        v["event"] == "toplevel_added" && v["app_id"] == long(MANY - 1).as_str()
            || v["event"] == "sync"
                && v["toplevels"]
                    .as_array()
                    .is_some_and(|t| t.len() == MANY + 1)
    }));

    let toplevels = KokectlEvents::start(&s, &["--kind", "toplevels"]);
    let joined = toplevels.until("the long snapshot", |v| v["event"] == "sync");
    let sync = json(&joined[0]);
    let seq = sync["seq"].as_u64().expect("a seq");
    assert!(
        seq > 1,
        "a snapshot of {} bytes in one line",
        joined[0].len()
    );
    assert!(
        joined[0].len() > koke_ipc::MAX_LINE,
        "{} bytes",
        joined[0].len()
    );
    let snapshot: Snapshot = koke_ipc::reply::decode(sync).expect("a snapshot");
    assert_eq!(snapshot.outputs, None, "toplevels alone");
    assert_eq!(snapshot.toplevels.map(|t| t.len()), Some(MANY + 1));

    app.unmap(window).expect("unmapped");
    app.roundtrip_blocking().expect("a round trip");
    let removed = |v: &Value| v["event"] == "toplevel_removed";
    let gone = toplevels.until("the window gone", removed);
    assert!(gone.last().is_some_and(|l| l.contains("toplevel_removed")));
    read.extend(all.until("the window gone", removed));

    for line in read.iter().chain(&joined).chain(&gone) {
        assert!(!line.contains(MARKER), "a title reached kokectl");
    }
    toplevels.interrupt();
    all.interrupt();
    drop(many);
    drop(app);
    s.close_from_host();
}

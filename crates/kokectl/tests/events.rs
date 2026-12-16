// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl events` against a fake kokeWM (m6-plan 4.7, I3): the subscription it sends, the
//! stream relayed a line at a time with a snapshot's chunks joined, and how it ends: kokeWM's
//! end of the stream exits 3, a refusal 1, and a reader that stops reading 0.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use tempfile::TempDir;

/// How long a test waits for kokectl's connection, a line, or its end.
const WAIT: Duration = Duration::from_secs(10);

fn private_dir() -> TempDir {
    tempfile::Builder::new()
        .prefix("kokectl-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("a directory under the target directory")
}

/// kokectl run with `args` against the socket at `path`, its standard output piped.
fn kokectl(args: &[&str], path: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_kokectl"))
        .args(args)
        .env_clear()
        .env("KOKEWM_SOCKET", path)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("kokectl runs")
}

/// The first connection to `listener`, within [`WAIT`], and the request line it sent.
fn accept(listener: &UnixListener) -> (UnixStream, String) {
    listener.set_nonblocking(true).expect("non-blocking");
    let mut waited = Duration::ZERO;
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock && waited < WAIT => {
                thread::sleep(Duration::from_millis(5));
                waited += Duration::from_millis(5);
            }
            Err(e) => panic!("no connection from kokectl: {e}"),
        }
    };
    stream.set_nonblocking(false).expect("blocking");
    let mut line = String::new();
    BufReader::new(&stream)
        .read_line(&mut line)
        .expect("the request");
    (stream, line)
}

/// kokectl's lines as they come.
fn lines(child: &mut Child) -> Receiver<String> {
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
    lines
}

/// kokectl's exit code, waiting at most [`WAIT`] (killed past it), and its standard error.
fn ended(mut child: Child) -> (Option<i32>, String) {
    let mut waited = Duration::ZERO;
    while child.try_wait().expect("its status").is_none() && waited < WAIT {
        thread::sleep(Duration::from_millis(20));
        waited += Duration::from_millis(20);
    }
    if child.try_wait().expect("its status").is_none() {
        child.kill().expect("kokectl is killed");
    }
    let output = child.wait_with_output().expect("its output");
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn chunk(seq: u64, index: u64, last: bool, data: &str) -> String {
    let data = serde_json::Value::String(data.into());
    format!(
        "{{\"seq\":{seq},\"event\":\"sync_chunk\",\"revision\":4,\"index\":{index},\
         \"last\":{last},\"data\":{data}}}\n"
    )
}

#[test]
fn a_stream_is_relayed_a_line_at_a_time_with_a_snapshots_chunks_joined() {
    let dir = private_dir();
    let path = dir.path().join("k.sock");
    let listener = UnixListener::bind(&path).expect("the fake's socket");
    let mut child = kokectl(&["events", "--kind", "toplevels,focus"], &path);
    let lines = lines(&mut child);
    let (mut stream, request) = accept(&listener);
    assert_eq!(
        request,
        "{\"request\":\"subscribe\",\"events\":[\"toplevels\",\"focus\"]}\n"
    );

    let snapshot = r#"{"toplevels":[{"id":"a.1","app_id":"foot","output":"DP-2","state":["activated"]}],"focus":{"toplevel":"a.1","output":"DP-2"}}"#;
    let (head, tail) = snapshot.split_at(50);
    stream
        .write_all((chunk(1, 0, false, head) + &chunk(2, 1, true, tail)).as_bytes())
        .expect("the snapshot is sent");
    let sync = lines.recv_timeout(WAIT).expect("the snapshot's line");
    assert_eq!(
        sync,
        format!(
            r#"{{"seq":2,"event":"sync","revision":4,{}"#,
            &snapshot[1..]
        )
    );

    // A change comes out on its own, while the stream stays open.
    let focus = r#"{"seq":3,"event":"focus","toplevel":null,"output":"DP-2"}"#;
    stream
        .write_all(format!("{focus}\n").as_bytes())
        .expect("a change is sent");
    assert_eq!(lines.recv_timeout(WAIT).expect("the change"), focus);
    thread::sleep(Duration::from_millis(300));
    assert!(
        child.try_wait().expect("its status").is_none(),
        "kokectl waits for more"
    );

    drop(stream);
    let (code, said) = ended(child);
    assert_eq!(code, Some(3), "{said}");
    assert!(said.contains("ended the event stream"), "{said}");
}

#[test]
fn a_refused_subscription_exits_1_with_kokewms_reason() {
    let dir = private_dir();
    let path = dir.path().join("k.sock");
    let listener = UnixListener::bind(&path).expect("the fake's socket");
    let child = kokectl(&["events"], &path);
    let (mut stream, request) = accept(&listener);
    assert_eq!(request, "{\"request\":\"subscribe\",\"events\":[]}\n");
    stream
        .write_all(b"{\"error\":{\"code\":\"refused\",\"message\":\"16 subscribers\"}}\n")
        .expect("the refusal is sent");

    let (code, said) = ended(child);

    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("16 subscribers"), "{said}");
}

/// `kokectl events | head -1`: once its reader is gone, kokectl ends (0) at its next line.
#[test]
fn a_reader_that_stops_reading_ends_kokectl_with_0() {
    let dir = private_dir();
    let path = dir.path().join("k.sock");
    let listener = UnixListener::bind(&path).expect("the fake's socket");
    let mut child = kokectl(&["events"], &path);
    let (mut stream, _) = accept(&listener);
    let sync = "{\"seq\":1,\"event\":\"sync\",\"revision\":1}\n";
    stream.write_all(sync.as_bytes()).expect("the snapshot");
    let mut out = BufReader::new(child.stdout.take().expect("its output"));
    let mut first = String::new();
    out.read_line(&mut first).expect("the first line");
    assert_eq!(first, sync);
    drop(out);

    for seq in 2..20 {
        let line =
            format!("{{\"seq\":{seq},\"event\":\"capture\",\"active\":true,\"sessions\":1}}\n");
        if stream.write_all(line.as_bytes()).is_err() {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }

    let (code, said) = ended(child);
    assert_eq!(code, Some(0), "{said}");
}

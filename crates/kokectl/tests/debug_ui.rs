// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl debug ui WINDOW` against a fake kokeWM (CP-M6-3 G5-2): a text form longer than a
//! line comes in pages, which kokectl asks for in turn on one connection and prints whole,
//! exiting 0.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::net::UnixListener;
use std::path::Path;
use std::process::{Command, Output};
use std::thread;
use std::time::Duration;

use koke_ipc::reply::{Ui, UiInsets, UiWindow};
use koke_ipc::{LineCodec, Request, Response, TextPage};
use tempfile::TempDir;

/// How long the fake waits for kokectl's connection.
const WAIT: Duration = Duration::from_secs(10);
/// The fake's pages (kokeWM's are of 128 KiB).
const PAGE: usize = 300 << 10;

fn private_dir() -> TempDir {
    tempfile::Builder::new()
        .prefix("kokectl-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("a directory under the target directory")
}

/// The answer of a page of `text` from `from`: window `a.1`, decorated by revision 7.
fn page(text: &str, from: usize) -> Response {
    let mut end = (from + PAGE).min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Response::ok(&Ui {
        counts: vec![],
        windows: vec![UiWindow {
            id: "a.1".into(),
            app_id: "foot".into(),
            shows: "decorated".into(),
            revision: Some(7),
            insets: UiInsets::default(),
            nodes: 4,
            text: Some(text[from..end].into()),
            text_next: (end < text.len()).then_some(end as u64),
        }],
    })
}

/// A kokeWM that answers every request of the first connection to `path` with the page of
/// `text` it asks for: the requests it got.
fn serve_pages(path: &Path, text: String) -> thread::JoinHandle<Vec<Request>> {
    let listener = UnixListener::bind(path).expect("the fake's socket");
    listener.set_nonblocking(true).expect("non-blocking");
    thread::spawn(move || {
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
        let mut requests = Vec::new();
        let mut reader = BufReader::new(&stream);
        let codec = LineCodec::default();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).expect("a request") == 0 {
                return requests;
            }
            let request: Request = serde_json::from_str(&line).expect("a request");
            let from = match &request {
                Request::DebugUi {
                    window: Some(_),
                    text_page: None,
                } => 0,
                Request::DebugUi {
                    window: Some(_),
                    text_page: Some(TextPage { revision: 7, from }),
                } => usize::try_from(*from).expect("a byte"),
                other => panic!("{other:?}"),
            };
            requests.push(request);
            (&stream)
                .write_all(&codec.encode(&page(&text, from)).expect("a line"))
                .expect("the answer is sent");
        }
    })
}

fn kokectl(args: &[&str], path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kokectl"))
        .args(args)
        .env_clear()
        .env("KOKEWM_SOCKET", path)
        .output()
        .expect("kokectl runs")
}

#[test]
fn a_text_form_in_pages_is_printed_whole() {
    let dir = private_dir();
    let path = dir.path().join("k.sock");
    // 1.2 MiB of lines, a few of them not ASCII: longer than a line of kokeWM's.
    let text: String = (0..12_000)
        .map(|n| format!("node {n:05} 窓の飾り {}\n", "x".repeat(80)))
        .collect();
    assert!(text.len() > koke_ipc::MAX_LINE);
    let fake = serve_pages(&path, text.clone());

    let output = kokectl(&["debug", "ui", "a.1"], &path);

    let requests = fake.join().expect("the fake ran");
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let printed = String::from_utf8(output.stdout).expect("UTF-8");
    assert_eq!(
        printed,
        format!(
            "counts: none (kokeWM holds no decorations)\n\
             a.1 foot: decorated revision 7 insets 0 0 0 0 nodes 4\n{text}"
        )
    );
    assert!(
        requests.len() >= text.len().div_ceil(PAGE),
        "{} requests",
        requests.len()
    );
}

/// A kokeWM that answers the requests of the first connection to `path` with `answers` in
/// turn, and ends the connection after the last.
fn serve_answers(path: &Path, answers: Vec<Response>) -> thread::JoinHandle<()> {
    let listener = UnixListener::bind(path).expect("the fake's socket");
    listener.set_nonblocking(true).expect("non-blocking");
    thread::spawn(move || {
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
        let mut reader = BufReader::new(&stream);
        let codec = LineCodec::default();
        for answer in answers {
            let mut line = String::new();
            if reader.read_line(&mut line).expect("a request") == 0 {
                return;
            }
            (&stream)
                .write_all(&codec.encode(&answer).expect("a line"))
                .expect("the answer is sent");
        }
    })
}

/// A page of window `id`'s text form of `revision`.
fn page_of(id: &str, revision: u64, text: &str, next: Option<u64>) -> Response {
    Response::ok(&Ui {
        counts: vec![],
        windows: vec![UiWindow {
            id: id.into(),
            app_id: "foot".into(),
            shows: "decorated".into(),
            revision: Some(revision),
            insets: UiInsets::default(),
            nodes: 4,
            text: Some(text.into()),
            text_next: next,
        }],
    })
}

// CP-M6-4's H5-3: a later page kokectl cannot join is an answer it does not understand (3, as
// the man page's EXIT STATUS says), and kokeWM's own error stays a refusal (1).
#[test]
fn a_page_that_is_not_the_next_exits_3_and_a_refusal_1() {
    let cases = [
        (page_of("a.1", 8, "cd", None), 3, "not understood"),
        (page_of("b.2", 7, "cd", None), 3, "not understood"),
        (page_of("a.1", 7, "cd", Some(9)), 3, "not understood"),
        (
            Response::error(koke_ipc::ErrorCode::Failed, "kokeWM failed"),
            1,
            "refused",
        ),
    ];
    for (later, code, said) in cases {
        let dir = private_dir();
        let path = dir.path().join("k.sock");
        let fake = serve_answers(&path, vec![page_of("a.1", 7, "ab", Some(2)), later.clone()]);

        let output = kokectl(&["debug", "ui", "a.1"], &path);

        fake.join().expect("the fake ran");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(code), "{later:?}: {stderr}");
        assert!(stderr.contains(said), "{later:?}: {stderr}");
        assert!(output.stdout.is_empty(), "{later:?}");
    }
}

// CP-M6-R R5-2: a first page of no window (kokeWM names the window asked for, or answers
// `not_found`) is an answer kokectl does not understand: 3, and nothing printed (not "no
// mapped windows" and 0).
#[test]
fn a_first_page_of_no_window_exits_3() {
    let dir = private_dir();
    let path = dir.path().join("k.sock");
    let none = Response::ok(&Ui {
        counts: vec![],
        windows: vec![],
    });
    let fake = serve_answers(&path, vec![none]);

    let output = kokectl(&["debug", "ui", "a.1"], &path);

    fake.join().expect("the fake ran");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(3), "{stderr}");
    assert!(stderr.contains("not understood"), "{stderr}");
    assert!(output.stdout.is_empty(), "{:?}", output.stdout);
}

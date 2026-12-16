// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl screenshot window` against a fake kokeWM (judgment-log 149, D21): kokectl asks for
//! the shot, then for its state until it is written, and copies the picture from the fake's
//! spool (a directory named `*-shots` with no group or other bits, the file `<ticket>.png`) to
//! its file through a temporary file beside it and a rename, or to the standard output, and
//! removes the spool file. A refusal, a failure, a reply naming another file and a picture
//! that cannot be copied or put in place exit 1 and leave no file.

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use koke_ipc::reply::{ScreenshotStatus, ScreenshotTicket};
use koke_ipc::{ErrorCode, LineCodec, Request, Response};
use tempfile::TempDir;

/// How often, and how many times, the fake looks for kokectl's connection (10 s in all).
const ACCEPT_POLL: Duration = Duration::from_millis(5);
const ACCEPT_POLLS: u32 = 2000;
/// The ticket the fake answers, and another one.
const TICKET: &str = "shot-0123456789abcdef";
const OTHER_TICKET: &str = "shot-fedcba9876543210";
/// The bytes of the fake's picture (kokectl copies them as they are).
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\nthe fake's picture";
const SENTINEL: &[u8] = b"a file of the user's";

/// A directory of its own, under the target directory.
fn private_dir() -> TempDir {
    tempfile::Builder::new()
        .prefix("kokectl-")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .expect("a directory under the target directory")
}

/// A test's places: the fake's socket, its spool (`kokewm-test-0-shots`, 0700, as kokeWM
/// makes it) and the directory kokectl writes into.
struct Places {
    dir: TempDir,
    socket: PathBuf,
    spool: PathBuf,
    out: PathBuf,
}

impl Places {
    fn new() -> Self {
        let dir = private_dir();
        let socket = dir.path().join("k.sock");
        let spool = directory(dir.path(), "kokewm-test-0-shots", 0o700);
        let out = directory(dir.path(), "out", 0o755);
        Self {
            dir,
            socket,
            spool,
            out,
        }
    }

    /// The file kokectl is asked to write.
    fn file(&self) -> PathBuf {
        self.out.join("shot.png")
    }

    /// A file of the user's that kokectl must leave as it is.
    fn sentinel(&self) -> PathBuf {
        let path = self.dir.path().join("sentinel");
        fs::write(&path, SENTINEL).expect("the sentinel");
        path
    }
}

/// The directory `name` in `parent`, with `mode`.
fn directory(parent: &Path, name: &str, mode: u32) -> PathBuf {
    let path = parent.join(name);
    fs::create_dir(&path).expect("a directory");
    fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("its mode");
    path
}

/// The picture of `ticket` written into `dir`, 0600 as kokeWM writes it: its path.
fn picture(dir: &Path, ticket: &str) -> PathBuf {
    let path = dir.join(format!("{ticket}.png"));
    fs::write(&path, PICTURE).expect("the picture");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).expect("0600");
    path
}

fn ticket() -> Response {
    Response::ok(&ScreenshotTicket {
        ticket: TICKET.into(),
    })
}

fn pending() -> Response {
    Response::ok(&ScreenshotStatus::Pending)
}

fn written(path: &Path) -> Response {
    written_as(path, None, true)
}

fn written_as(path: &Path, undressed: Option<&str>, ready: bool) -> Response {
    Response::ok(&ScreenshotStatus::Written {
        path: path.to_str().expect("a UTF-8 path").into(),
        width: 86,
        height: 95,
        scale: 1.5,
        dressed: undressed.is_none(),
        undressed: undressed.map(Into::into),
        ready,
    })
}

/// The requests kokectl sends for a shot of `window` with `shadow` that kokeWM answers
/// written after `pendings` pendings.
fn conversation(window: Option<&str>, shadow: bool, pendings: usize) -> Vec<Request> {
    let mut requests = vec![Request::ScreenshotWindow {
        window: window.map(Into::into),
        shadow,
    }];
    requests.extend((0..=pendings).map(|_| Request::ScreenshotStatus {
        ticket: TICKET.into(),
    }));
    requests
}

/// A kokeWM that answers the requests of the first connection to `path` with `answers` in
/// turn, and reports the requests it got (none if kokectl did not connect).
fn serve(path: &Path, answers: Vec<Response>) -> JoinHandle<Vec<Request>> {
    let listener = UnixListener::bind(path).expect("the fake's socket");
    listener
        .set_nonblocking(true)
        .expect("a non-blocking socket");
    thread::spawn(move || {
        let mut polls = 0;
        let stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock && polls < ACCEPT_POLLS => {
                    polls += 1;
                    thread::sleep(ACCEPT_POLL);
                }
                Err(_) => return Vec::new(),
            }
        };
        stream.set_nonblocking(false).expect("a blocking stream");
        let mut reader = BufReader::new(&stream);
        let codec = LineCodec::default();
        let mut requests = Vec::new();
        for answer in answers {
            let mut line = String::new();
            if reader.read_line(&mut line).expect("a request") == 0 {
                break;
            }
            requests.push(serde_json::from_str(&line).expect("a request"));
            (&stream)
                .write_all(&codec.encode(&answer).expect("a line"))
                .expect("the answer is sent");
        }
        requests
    })
}

/// kokectl with `args`, finding the fake at `socket` alone.
fn kokectl(args: &[&str], socket: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kokectl"))
        .args(args)
        .env_clear()
        .env("KOKEWM_SOCKET", socket)
        .output()
        .expect("kokectl runs")
}

/// kokectl with `args` under the file mode creation mask `umask` (set in its process only).
fn kokectl_under(umask: &str, args: &[&str], socket: &Path) -> Output {
    Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("umask {umask} && exec \"$0\" \"$@\""))
        .arg(env!("CARGO_BIN_EXE_kokectl"))
        .args(args)
        .env_clear()
        .env("KOKEWM_SOCKET", socket)
        .output()
        .expect("kokectl runs")
}

/// `screenshot window --focused -o FILE`.
fn shoot_into(file: &Path) -> Vec<&str> {
    let file = file.to_str().expect("a UTF-8 path");
    vec!["screenshot", "window", "--focused", "-o", file]
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("the directory")
        .map(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .into_string()
                .expect("a UTF-8 name")
        })
        .collect();
    names.sort();
    names
}

/// Whether anything (a symbolic link included) is at `path`.
fn is_there(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

#[test]
fn screenshot_window_writes_the_file_only_once_whole_and_takes_the_spool_file() {
    let places = Places::new();
    let picture = picture(&places.spool, TICKET);
    let fake = serve(
        &places.socket,
        vec![ticket(), pending(), pending(), written(&picture)],
    );

    let output = kokectl(&shoot_into(&places.file()), &places.socket);

    let requests = fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(fs::read(places.file()).expect("the file"), PICTURE);
    assert_eq!(
        names(&places.out),
        ["shot.png"],
        "no temporary file is left"
    );
    assert!(!is_there(&picture), "the spool file is taken");
    assert_eq!(requests, conversation(None, true, 2));
}

#[test]
fn screenshot_window_writes_the_picture_to_the_standard_output() {
    let places = Places::new();
    let picture = picture(&places.spool, TICKET);
    let fake = serve(&places.socket, vec![ticket(), pending(), written(&picture)]);

    let output = kokectl(
        &[
            "screenshot",
            "window",
            "--id",
            "0000002a.7",
            "--no-shadow",
            "-o",
            "-",
        ],
        &places.socket,
    );

    let requests = fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, PICTURE);
    assert!(!is_there(&picture), "the spool file is taken");
    assert_eq!(names(&places.out), Vec::<String>::new());
    assert_eq!(requests, conversation(Some("0000002a.7"), false, 1));
}

#[test]
fn a_failed_screenshot_leaves_no_file_and_exits_1() {
    let places = Places::new();
    let fake = serve(
        &places.socket,
        vec![
            ticket(),
            pending(),
            Response::error(ErrorCode::Failed, "the window went away"),
        ],
    );

    let output = kokectl(&shoot_into(&places.file()), &places.socket);

    let requests = fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        stderr(&output).contains("the window went away"),
        "{output:?}"
    );
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(names(&places.out), Vec::<String>::new());
    assert_eq!(requests, conversation(None, true, 1));
}

#[test]
fn a_refused_screenshot_exits_1_before_any_file() {
    for (code, message) in [
        (ErrorCode::NotFound, "no window has the focus"),
        (ErrorCode::Refused, "the session is locked"),
    ] {
        let places = Places::new();
        let fake = serve(&places.socket, vec![Response::error(code, message)]);

        let output = kokectl(&shoot_into(&places.file()), &places.socket);

        let requests = fake.join().expect("the fake ran");
        assert_eq!(output.status.code(), Some(1), "{code}: {output:?}");
        let said = stderr(&output);
        assert!(
            said.contains(&code.to_string()) && said.contains(message),
            "{said}"
        );
        assert_eq!(names(&places.out), Vec::<String>::new(), "{code}");
        assert_eq!(requests.len(), 1, "{code}: no state is asked: {requests:?}");
    }
}

#[test]
fn a_picture_that_cannot_be_copied_leaves_no_file_and_exits_1() {
    let places = Places::new();
    let missing = places.spool.join(format!("{TICKET}.png"));
    let fake = serve(&places.socket, vec![ticket(), written(&missing)]);

    let output = kokectl(&shoot_into(&places.file()), &places.socket);

    fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(names(&places.out), Vec::<String>::new());
}

#[test]
fn a_picture_replaces_its_file_and_never_writes_through_it() {
    let places = Places::new();
    let sentinel = places.sentinel();
    symlink(&sentinel, places.file()).expect("FILE is a symbolic link");
    let picture = picture(&places.spool, TICKET);
    let fake = serve(&places.socket, vec![ticket(), written(&picture)]);

    let output = kokectl(&shoot_into(&places.file()), &places.socket);

    fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(fs::read(&sentinel).expect("the sentinel"), SENTINEL);
    let file = fs::symlink_metadata(places.file()).expect("the file");
    assert!(file.file_type().is_file(), "{file:?}");
    assert_eq!(fs::read(places.file()).expect("the file"), PICTURE);
    assert_eq!(names(&places.out), ["shot.png"]);
}

#[test]
fn a_file_that_cannot_be_replaced_leaves_no_temporary_file() {
    let places = Places::new();
    let taken = places.file();
    fs::create_dir(&taken).expect("FILE is a directory");
    fs::write(taken.join("kept"), SENTINEL).expect("a file in it");
    let picture = picture(&places.spool, TICKET);
    let fake = serve(&places.socket, vec![ticket(), written(&picture)]);

    let output = kokectl(&shoot_into(&taken), &places.socket);

    fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        names(&places.out),
        ["shot.png"],
        "no temporary file is left"
    );
    assert_eq!(names(&taken), ["kept"]);
    assert_eq!(fs::read(taken.join("kept")).expect("kept"), SENTINEL);
    assert!(!is_there(&picture), "the spool file is taken");
}

#[test]
fn a_file_that_cannot_be_created_still_takes_the_spool_file() {
    let places = Places::new();
    let missing = places.out.join("missing");
    let picture = picture(&places.spool, TICKET);
    let fake = serve(&places.socket, vec![ticket(), written(&picture)]);

    let output = kokectl(&shoot_into(&missing.join("shot.png")), &places.socket);

    fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(!is_there(&missing));
    assert!(!is_there(&picture), "the spool file is taken");
}

/// Each reply names a file kokeWM's spool would not hold for this ticket, by one clause of
/// the check alone: a directory not named `*-shots`, another ticket's name, a directory with
/// group bits, a relative path.
#[test]
fn a_reply_naming_a_file_outside_the_spool_is_refused_and_the_file_kept() {
    let places = Places::new();
    let pictures = directory(places.dir.path(), "kokewm-test-0-pictures", 0o700);
    let open = directory(places.dir.path(), "open-shots", 0o750);
    let cases = [
        picture(&pictures, TICKET),
        picture(&places.spool, OTHER_TICKET),
        picture(&open, TICKET),
    ];
    let relative = Path::new("kokewm-test-0-shots").join(format!("{TICKET}.png"));
    for path in cases
        .iter()
        .map(PathBuf::as_path)
        .chain([relative.as_path()])
    {
        let socket = places.dir.path().join("refused.sock");
        let fake = serve(&socket, vec![ticket(), written(path)]);

        let output = kokectl(&shoot_into(&places.file()), &socket);

        fake.join().expect("the fake ran");
        fs::remove_file(&socket).expect("the socket is removed");
        assert_eq!(output.status.code(), Some(1), "{path:?}: {output:?}");
        assert_eq!(names(&places.out), Vec::<String>::new(), "{path:?}");
    }
    for path in &cases {
        assert_eq!(fs::read(path).expect("the file is kept"), PICTURE);
    }
}

#[test]
fn a_spool_file_replaced_by_a_symlink_is_not_read() {
    let places = Places::new();
    let sentinel = places.sentinel();
    let link = places.spool.join(format!("{TICKET}.png"));
    symlink(&sentinel, &link).expect("the spool file is a symbolic link");
    let fake = serve(&places.socket, vec![ticket(), written(&link)]);

    let output = kokectl(&shoot_into(&places.file()), &places.socket);

    fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(names(&places.out), Vec::<String>::new());
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(fs::read(&sentinel).expect("the sentinel"), SENTINEL);
}

/// The orchestrator's UQ1 (judgment-log 149): the file follows the umask, as grim's and tee's
/// do (the spool's stays 0600).
#[test]
fn a_written_file_follows_the_umask() {
    for (umask, mode) in [("027", 0o640), ("002", 0o664)] {
        let places = Places::new();
        let picture = picture(&places.spool, TICKET);
        let fake = serve(&places.socket, vec![ticket(), written(&picture)]);

        let output = kokectl_under(umask, &shoot_into(&places.file()), &places.socket);

        fake.join().expect("the fake ran");
        assert_eq!(output.status.code(), Some(0), "{umask}: {output:?}");
        let made = fs::metadata(places.file()).expect("the file");
        assert_eq!(made.permissions().mode() & 0o777, mode, "umask {umask}");
    }
}

#[test]
fn an_undressed_or_unready_picture_is_told_on_the_standard_error() {
    let places = Places::new();
    let reason = "the window draws its own decoration";
    let unready = picture(&places.spool, TICKET);
    let fake = serve(
        &places.socket,
        vec![ticket(), written_as(&unready, Some(reason), false)],
    );

    let output = kokectl(&shoot_into(&places.file()), &places.socket);

    fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let said = stderr(&output);
    assert!(said.contains(reason), "{said}");
    assert!(said.contains("was up"), "{said}");
    assert_eq!(fs::read(places.file()).expect("the file"), PICTURE);

    let places = Places::new();
    let ready = picture(&places.spool, TICKET);
    let fake = serve(&places.socket, vec![ticket(), written(&ready)]);
    let output = kokectl(&shoot_into(&places.file()), &places.socket);
    fake.join().expect("the fake ran");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        stderr(&output),
        "",
        "a dressed and ready picture is told nothing"
    );
}

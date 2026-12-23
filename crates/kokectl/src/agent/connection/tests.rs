// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::{IoSlice, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd};
use std::thread;

use rustix::fs::{MemfdFlags, fstat, memfd_create};
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
use serde_json::json;

use super::*;

const PATIENCE: Duration = Duration::from_secs(5);

/// Sends `bytes` at once, with `fds` beside them.
pub(crate) fn send_with(stream: &UnixStream, bytes: &[u8], fds: &[BorrowedFd<'_>]) {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
    let mut ancillary = SendAncillaryBuffer::new(&mut space);
    assert!(ancillary.push(SendAncillaryMessage::ScmRights(fds)));
    let sent = sendmsg(
        stream,
        &[IoSlice::new(bytes)],
        &mut ancillary,
        SendFlags::NOSIGNAL,
    );
    assert_eq!(sent, Ok(bytes.len()));
}

fn file() -> OwnedFd {
    memfd_create("kokectl-connection-test", MemfdFlags::CLOEXEC).unwrap()
}

fn same_file(a: &OwnedFd, b: &OwnedFd) -> bool {
    let of = |fd| fstat(fd).map(|stat| (stat.st_dev, stat.st_ino)).unwrap();
    of(a) == of(b)
}

fn connected() -> (Connection, UnixStream) {
    let (stream, server) = UnixStream::pair().unwrap();
    (Connection::over(stream), server)
}

#[test]
fn a_call_brings_the_file_its_reply_tells_of() {
    let (mut connection, server) = connected();
    let sent = file();
    send_with(
        &server,
        b"{\"fd\":true,\"id\":1,\"ok\":true}\n",
        &[sent.as_fd()],
    );
    let (reply, fd) = connection.call_fd(json!({}), PATIENCE).unwrap();
    assert_eq!(reply["id"], 1);
    let fd = fd.unwrap();
    assert!(same_file(&fd, &sent));
    let flags = rustix::io::fcntl_getfd(&fd).unwrap();
    assert!(flags.contains(rustix::io::FdFlags::CLOEXEC));

    send_with(
        &server,
        b"{\"fd\":true,\"id\":2,\"ok\":true}\n",
        &[sent.as_fd()],
    );
    assert_eq!(connection.call(json!({}), PATIENCE).unwrap()["id"], 2);
    (&server)
        .write_all(b"{\"fd\":true,\"id\":3,\"ok\":true}\n")
        .unwrap();
    let (_, fd) = connection.call_fd(json!({}), PATIENCE).unwrap();
    assert!(fd.is_none(), "neither the one before nor any other");
}

/// Everything is there before the first read, which takes the lines up to the first file.
#[test]
fn files_stay_with_their_replies_when_several_are_read_at_once() {
    let (mut connection, server) = connected();
    let (first, second) = (file(), file());
    (&server).write_all(b"{\"n\":1}\n{\"n\":2}\n").unwrap();
    send_with(&server, b"{\"fd\":true,\"n\":3}\n", &[first.as_fd()]);
    (&server).write_all(b"{\"n\":4}\n").unwrap();
    send_with(&server, b"{\"fd\":true,\"n\":5}\n", &[second.as_fd()]);
    (&server).write_all(b"{\"n\":6}\n").unwrap();
    for n in 1..=6 {
        let (reply, fd) = connection.receive(PATIENCE).unwrap();
        assert_eq!(reply["n"], n);
        let own = match n {
            3 => Some(&first),
            5 => Some(&second),
            _ => None,
        };
        assert_eq!(fd.is_some(), own.is_some(), "{n}");
        assert!(fd.iter().zip(own).all(|(fd, own)| same_file(fd, own)));
    }
}

#[test]
fn a_file_no_reply_tells_of_is_not_taken_for_the_next_ones() {
    let (mut connection, server) = connected();
    let (stray, own) = (file(), file());
    send_with(&server, b"{\"n\":1}\n", &[stray.as_fd()]);
    assert!(connection.receive(PATIENCE).unwrap().1.is_none());
    send_with(&server, b"{\"fd\":true,\"n\":2}\n", &[own.as_fd()]);
    let (_, fd) = connection.receive(PATIENCE).unwrap();
    assert!(same_file(&fd.unwrap(), &own));
}

/// Three do not fit where one is expected: the kernel cuts them, and says so.
#[test]
fn files_that_did_not_get_here_whole_cost_only_their_own_reply() {
    let (mut connection, server) = connected();
    let (cut, own) = (file(), file());
    let cut = [cut.as_fd(), cut.as_fd(), cut.as_fd()];
    for sent in [&cut[..], &cut[..2]] {
        send_with(&server, b"{\"fd\":true,\"n\":1}\n", sent);
        send_with(&server, b"{\"fd\":true,\"n\":2}\n", &[own.as_fd()]);
        assert!(connection.receive(PATIENCE).unwrap().1.is_none());
        let (reply, fd) = connection.receive(PATIENCE).unwrap();
        assert_eq!(reply["n"], 2);
        assert!(same_file(&fd.unwrap(), &own));
    }
    // The end of the first line is read together with the second, and its file.
    send_with(&server, b"{\"fd\":true,", &cut);
    (&server).write_all(b"\"n\":1}\n").unwrap();
    send_with(&server, b"{\"fd\":true,\"n\":2}\n", &[own.as_fd()]);
    assert!(connection.receive(PATIENCE).unwrap().1.is_none());
    let (_, fd) = connection.receive(PATIENCE).unwrap();
    assert!(same_file(&fd.unwrap(), &own));
}

#[test]
fn a_reply_in_pieces_keeps_its_file_and_one_past_the_limit_is_refused() {
    let (mut connection, server) = connected();
    let own = file();
    let sending = thread::spawn({
        let own = own.try_clone().unwrap();
        move || {
            send_with(&server, b"{\"fd\":tr", &[own.as_fd()]);
            for piece in [&b"ue,\"n\""[..], b":1}", b"\n"] {
                thread::sleep(Duration::from_millis(5));
                (&server).write_all(piece).unwrap();
            }
            let long = format!("{{\"fd\":true,\"n\":\"{}\"}}\n", "x".repeat(MAX_REPLY));
            let _ = (&server).write_all(long.as_bytes());
        }
    });
    let (reply, fd) = connection.receive(PATIENCE).unwrap();
    assert_eq!(reply["n"], 1);
    assert!(same_file(&fd.unwrap(), &own));
    let error = connection.receive(PATIENCE).unwrap_err();
    assert!(error.to_string().contains("oversized"), "{error}");
    drop(connection);
    sending.join().unwrap();
}

#[test]
fn only_a_hello_that_names_the_file_operation_allows_it() {
    for (capabilities, supported) in [
        (json!(["observe", "image_fd"]), true),
        (json!(["observe", "wait"]), false),
        (json!([]), false),
        (Value::Null, false),
    ] {
        let (stream, server) = UnixStream::pair().unwrap();
        let hello = json!({"ok":true,"id":1,"version":2,"environment":"host",
            "capabilities":capabilities});
        writeln!(&server, "{hello}").unwrap();
        let connection = Connection::open(stream, "host", None).unwrap();
        assert_eq!(connection.supports_image_fd(), supported, "{capabilities}");
    }
}

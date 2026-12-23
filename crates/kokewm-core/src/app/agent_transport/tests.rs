// SPDX-License-Identifier: GPL-3.0-or-later

use std::io::{IoSliceMut, Read, Write};
use std::mem::MaybeUninit;
use std::net::Shutdown;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use calloop::EventLoop;
use calloop::ping::Ping;
use rustix::fs::{MemfdFlags, fstat, memfd_create};
use rustix::net::{RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, recvmsg};
use serde_json::{Value, json};

use super::{AgentReply, AgentServer, Endpoint, MAX_PEERS, REPLY_LIMIT, REQUEST_LIMIT, send};

#[derive(Default)]
struct Session {
    pids: Vec<u32>,
    commands: Vec<(u64, Value)>,
    disconnected: Vec<u64>,
    ticks: usize,
    notice: bool,
    wake: Option<Ping>,
    later: Vec<(u64, Value)>,
    refuse: bool,
    /// What a command `file` is answered with.
    file: Option<OwnedFd>,
}

impl Endpoint for Session {
    fn connect(&mut self, pid: u32) -> Option<u64> {
        if self.refuse {
            return None;
        }
        self.pids.push(pid);
        Some(self.pids.len() as u64)
    }

    fn command(&mut self, peer: u64, request: Value) -> Option<AgentReply> {
        let later = request["op"] == "later";
        let fd = self.file.take_if(|_| request["op"] == "file");
        self.commands.push((peer, request));
        let body = json!({"peer":peer});
        (!later).then_some(AgentReply { body, fd })
    }

    fn disconnect(&mut self, peer: u64) {
        self.disconnected.push(peer);
    }

    fn tick(&mut self) -> bool {
        self.ticks += 1;
        self.notice
    }

    fn wake_with(&mut self, wake: Ping) {
        self.wake = Some(wake);
    }

    fn replies(&mut self) -> Vec<(u64, Value)> {
        std::mem::take(&mut self.later)
    }
}

impl Session {
    fn reply_later(&mut self, peer: u64, reply: Value) {
        self.later.push((peer, reply));
        self.wake.as_ref().unwrap().ping();
    }
}

struct Harness {
    session: Session,
    events: EventLoop<'static, Session>,
    server: AgentServer,
    dir: tempfile::TempDir,
}

impl Harness {
    fn start() -> Self {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        let dir = tempfile::tempdir_in(base.canonicalize().unwrap()).unwrap();
        let events = EventLoop::try_new().unwrap();
        let mut server = AgentServer::private();
        server
            .open(&events.handle(), &dir.path().join("k.sock"))
            .unwrap();
        Self {
            session: Session::default(),
            events,
            server,
            dir,
        }
    }

    fn connect(&self) -> UnixStream {
        let stream = UnixStream::connect(self.dir.path().join("k.sock.agent")).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(1)))
            .unwrap();
        stream
    }

    fn dispatch(&mut self) {
        self.events
            .dispatch(Some(Duration::ZERO), &mut self.session)
            .unwrap();
    }
}

#[test]
fn split_and_coalesced_lines_use_connection_identity_and_eof_revokes_only_that_peer() {
    let mut h = Harness::start();
    let mut first = h.connect();
    let mut second = h.connect();
    h.dispatch();
    assert_eq!(h.session.pids, [std::process::id(); 2]);
    first.write_all(b"{\"peer\":").unwrap();
    h.dispatch();
    assert!(h.session.commands.is_empty());
    first.write_all(b"2}\n{}\n").unwrap();
    h.dispatch();
    assert_eq!(h.session.commands, [(1, json!({"peer":2})), (1, json!({}))]);
    let mut replies = [0; 22];
    first.read_exact(&mut replies).unwrap();
    assert_eq!(&replies, b"{\"peer\":1}\n{\"peer\":1}\n");
    first.shutdown(Shutdown::Write).unwrap();
    second.write_all(b"{}\n").unwrap();
    h.dispatch();
    assert_eq!(h.session.disconnected, [1]);
    assert_eq!(h.session.commands.last(), Some(&(2, json!({}))));
    h.server.close(&h.events.handle());
    assert!(!h.dir.path().join("k.sock.agent").exists());
    assert_eq!(second.read(&mut replies).unwrap(), 11);
    assert_eq!(second.read(&mut replies).unwrap(), 0);
}

#[test]
fn half_close_discards_queued_requests_and_bad_input_disconnects_immediately() {
    let mut h = Harness::start();
    let mut gone = h.connect();
    let mut broken = h.connect();
    let mut huge = h.connect();
    h.dispatch();
    gone.write_all(b"{\"op\":\"request\"}\n").unwrap();
    gone.shutdown(Shutdown::Write).unwrap();
    broken.write_all(b"not json\n").unwrap();
    huge.write_all(&vec![b'x'; REQUEST_LIMIT]).unwrap();
    for _ in 0..10 {
        h.dispatch();
    }
    assert!(h.session.commands.is_empty());
    h.session.disconnected.sort_unstable();
    assert_eq!(h.session.disconnected, [1, 2, 3]);
}

#[test]
fn connection_slots_are_bounded_and_reusable() {
    let mut h = Harness::start();
    let clients: Vec<_> = (0..=MAX_PEERS).map(|_| h.connect()).collect();
    h.dispatch();
    h.dispatch();
    assert_eq!(h.session.pids.len(), MAX_PEERS);
    clients[0].shutdown(Shutdown::Both).unwrap();
    h.dispatch();
    let _new = h.connect();
    h.dispatch();
    assert_eq!(h.session.pids.len(), MAX_PEERS + 1);
}

#[test]
fn timer_runs_through_the_final_notice_then_stops() {
    let mut h = Harness::start();
    let peer = h.connect();
    h.dispatch();
    h.session.notice = true;
    peer.shutdown(Shutdown::Both).unwrap();
    h.dispatch();
    assert_eq!(h.session.disconnected, [1]);
    for notice in [true, false] {
        h.session.notice = notice;
        let before = h.session.ticks;
        h.events
            .dispatch(Some(Duration::from_secs(1)), &mut h.session)
            .unwrap();
        assert_eq!(h.session.ticks, before + 1);
        assert_eq!(h.server.peers.borrow().timer.is_some(), notice);
    }
}

fn line(stream: &mut UnixStream) -> Value {
    let mut line = Vec::new();
    let mut byte = [0];
    while byte != *b"\n" {
        stream.read_exact(&mut byte).unwrap();
        line.push(byte[0]);
    }
    serde_json::from_slice(&line).unwrap()
}

/// The next bytes of `stream`, at most `most`, and the fds that came with them.
pub(in crate::app) fn receive(stream: &UnixStream, most: usize) -> (Vec<u8>, Vec<OwnedFd>) {
    let mut bytes = vec![0; most];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(4))];
    let mut ancillary = RecvAncillaryBuffer::new(&mut space);
    let received = recvmsg(
        stream,
        &mut [IoSliceMut::new(&mut bytes)],
        &mut ancillary,
        RecvFlags::CMSG_CLOEXEC,
    )
    .unwrap();
    assert!(!received.flags.contains(ReturnFlags::CTRUNC));
    bytes.truncate(received.bytes);
    let mut fds = Vec::new();
    for message in ancillary.drain() {
        match message {
            RecvAncillaryMessage::ScmRights(more) => fds.extend(more),
            _ => panic!("not a file"),
        }
    }
    (bytes, fds)
}

fn same_file(a: impl AsFd, b: impl AsFd) -> bool {
    let of = |fd| fstat(fd).map(|stat| (stat.st_dev, stat.st_ino)).unwrap();
    of(a.as_fd()) == of(b.as_fd())
}

#[test]
fn a_file_goes_with_the_first_byte_of_its_own_reply_alone() {
    let mut h = Harness::start();
    let mut client = h.connect();
    h.dispatch();
    let file = memfd_create("kokewm-reply-test", MemfdFlags::CLOEXEC).unwrap();
    h.session.file = Some(file.try_clone().unwrap());
    client.write_all(b"{}\n{\"op\":\"file\"}\n{}\n").unwrap();
    h.dispatch();
    let reply = b"{\"peer\":1}\n";
    assert_eq!(receive(&client, reply.len()).0, reply);
    let (first, fds) = receive(&client, 1);
    assert_eq!(first, b"{");
    let [received] = &fds[..] else {
        panic!("one file, not {fds:?}");
    };
    assert!(same_file(received, &file));
    let mut rest = Vec::new();
    while rest.len() < 2 * reply.len() - 1 {
        let (more, fds) = receive(&client, 64);
        assert!(fds.is_empty() && !more.is_empty());
        rest.extend(more);
    }
    assert_eq!(rest, [&reply[1..], reply].concat());
    assert!(h.session.disconnected.is_empty());
}

/// The client reads while the rest of the line is written.
#[test]
fn a_reply_longer_than_the_socket_takes_at_once_keeps_its_file_and_its_end() {
    let (client, server) = UnixStream::pair().unwrap();
    rustix::net::sockopt::set_socket_send_buffer_size(&server, 4096).unwrap();
    let file = memfd_create("kokewm-reply-test", MemfdFlags::CLOEXEC).unwrap();
    let reply = AgentReply {
        body: json!("x".repeat(REPLY_LIMIT - 3)),
        fd: Some(file.try_clone().unwrap()),
    };
    let sending = std::thread::spawn(move || send(&server, &reply));
    let (mut line, mut fds) = receive(&client, REPLY_LIMIT);
    while !line.ends_with(b"\n") {
        let (more, extra) = receive(&client, REPLY_LIMIT);
        assert!(!more.is_empty());
        line.extend(more);
        fds.extend(extra);
    }
    assert_eq!(sending.join().unwrap(), Some(()));
    assert_eq!(line.len(), REPLY_LIMIT);
    assert!(fds.len() == 1 && same_file(&fds[0], &file));
}

#[test]
fn a_client_that_went_or_does_not_read_costs_a_reply_with_a_file_its_connection() {
    let file = memfd_create("kokewm-reply-test", MemfdFlags::CLOEXEC).unwrap();
    let reply = AgentReply {
        body: json!({"fd":true}),
        fd: Some(file),
    };
    let (client, server) = UnixStream::pair().unwrap();
    server.set_nonblocking(true).unwrap();
    assert!((0..100_000).any(|_| send(&server, &reply).is_none()));
    drop(client);
    assert_eq!(send(&server, &reply), None);
}

#[test]
fn a_later_reply_wakes_the_loop_and_other_commands_go_on_meanwhile() {
    let mut h = Harness::start();
    let mut first = h.connect();
    let mut second = h.connect();
    h.dispatch();
    first.write_all(b"{\"op\":\"later\"}\n{}\n").unwrap();
    h.dispatch();
    assert_eq!(line(&mut first), json!({"peer":1}));
    let large = json!({"later":"x".repeat(REPLY_LIMIT - 20)});
    h.session.reply_later(1, large.clone());
    h.session.reply_later(9, json!("nobody"));
    h.dispatch();
    assert_eq!(line(&mut first), large);
    second.write_all(b"{}\n").unwrap();
    h.dispatch();
    assert_eq!(line(&mut second), json!({"peer":2}));
    assert!(h.session.disconnected.is_empty());
}

#[test]
fn a_client_that_does_not_read_its_later_replies_is_cut_off() {
    let mut h = Harness::start();
    let _slow = h.connect();
    let mut other = h.connect();
    h.dispatch();
    for _ in 0..64 {
        h.session
            .reply_later(1, json!("x".repeat(REPLY_LIMIT - 20)));
        h.dispatch();
    }
    h.dispatch();
    assert_eq!(h.session.disconnected, [1]);
    other.write_all(b"{}\n").unwrap();
    h.dispatch();
    assert_eq!(line(&mut other), json!({"peer":2}));
}

#[test]
fn a_private_server_serves_only_what_it_adopts_with_the_same_checks() {
    let mut events: EventLoop<'static, Session> = EventLoop::try_new().unwrap();
    let mut session = Session::default();
    let server = AgentServer::private();
    let mut clients = Vec::new();
    for _ in 0..=MAX_PEERS {
        let (client, served) = UnixStream::pair().unwrap();
        server.adopt(&events.handle(), served, &mut session);
        clients.push(client);
    }
    assert_eq!(session.pids, [std::process::id(); MAX_PEERS]);
    let mut refused = clients.pop().unwrap();
    assert_eq!(refused.read(&mut [0]).unwrap(), 0);
    clients[0].write_all(b"{}\n").unwrap();
    events.dispatch(Some(Duration::ZERO), &mut session).unwrap();
    assert_eq!(line(&mut clients[0]), json!({"peer":1}));
    server.close(&events.handle());
    assert_eq!(clients[1].read(&mut [0]).unwrap(), 0);
}

/// Whoever accepted a connection for a private server may keep a copy of its fd.
#[test]
fn a_copy_of_the_fd_elsewhere_keeps_no_ended_connection_open() {
    let mut events: EventLoop<'static, Session> = EventLoop::try_new().unwrap();
    let handle = events.handle();
    let mut session = Session::default();
    let server = AgentServer::private();
    let mut copies = Vec::new();
    let mut connect = |session: &mut Session| {
        let (client, served) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        copies.push(served.try_clone().unwrap());
        server.adopt(&handle, served, session);
        client
    };
    let mut clients: Vec<_> = (0..MAX_PEERS).map(|_| connect(&mut session)).collect();
    let mut over = connect(&mut session);
    assert_eq!(over.read(&mut [0]).unwrap(), 0, "past the limit");
    let mut broken = clients.remove(0);
    broken.write_all(b"not json\n").unwrap();
    events.dispatch(Some(Duration::ZERO), &mut session).unwrap();
    assert_eq!(broken.read(&mut [0]).unwrap(), 0, "malformed");
    session.refuse = true;
    let mut refused = connect(&mut session);
    assert_eq!(refused.read(&mut [0]).unwrap(), 0, "refused");
    server.close(&handle);
    for client in &mut clients {
        assert_eq!(client.read(&mut [0]).unwrap(), 0, "the server closed");
    }
}

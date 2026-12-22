// SPDX-License-Identifier: GPL-3.0-or-later

use std::ffi::OsStr;
use std::io::{BufRead as _, BufReader, IoSlice, Read as _, Write as _};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use calloop::EventLoop;
use koke_ipc::{Request, Response};
use rustix::net::{
    AddressFamily, SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketFlags, SocketType,
    sendmsg, socketpair,
};
use serde_json::Value;

use super::{AgentChannel, AgentSession};
use crate::app::State;
use crate::app::agent::Authority;
use crate::app::deferred::AppData;
use crate::app::runtime::sockets::{AgentEntrance, ClientSockets};
use crate::testkit::fixture::Fixture;
use crate::testkit::own_process::{alone_now, own_dirs, run_alone_with};

struct Session {
    fixture: Fixture,
    ended: u32,
}

impl AppData for Session {
    fn state_mut(&mut self) -> &mut State {
        self.fixture.state_mut()
    }
}

fn pair(kind: SocketType) -> (OwnedFd, OwnedFd) {
    socketpair(AddressFamily::UNIX, kind, SocketFlags::CLOEXEC, None).expect("a socket pair")
}

fn hand_over(owner: &OwnedFd, stream: &UnixStream) {
    let fds = [stream.as_fd()];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    assert!(control.push(SendAncillaryMessage::ScmRights(&fds)));
    sendmsg(
        owner,
        &[IoSlice::new(&[0])],
        &mut control,
        SendFlags::empty(),
    )
    .expect("the connection is sent");
}

#[test]
fn only_a_socket_pair_of_messages_is_a_channel() {
    let (_owner, channel) = pair(SocketType::SEQPACKET);
    AgentChannel::from_socket(&channel).expect("the channel");

    let (_other, stream) = pair(SocketType::STREAM);
    assert!(AgentChannel::from_socket(&stream).is_err());
    let null = std::fs::File::open("/dev/null").unwrap();
    assert!(AgentChannel::from_socket(&null).is_err());
}

/// The supervisor keeps a copy of each connection, to see it end: one that kokeWM closes or
/// refuses is over for its client all the same.
#[test]
fn a_connection_ended_here_is_over_though_its_sender_keeps_a_copy() {
    let mut event_loop: EventLoop<'static, Session> = EventLoop::try_new().expect("an event loop");
    let handle = event_loop.handle();
    let mut session = Session {
        fixture: Fixture::new().expect("a fixture"),
        ended: 0,
    };
    let (owner, theirs) = pair(SocketType::SEQPACKET);
    let channel = AgentChannel::from_socket(&theirs).expect("the channel");
    let served = AgentSession::open(&handle, channel, |_| {}).expect("the session");
    let mut connect = |session: &mut Session, line: &[u8]| {
        let (mut agent, kept) = UnixStream::pair().unwrap();
        agent.set_nonblocking(true).unwrap();
        agent.write_all(line).unwrap();
        hand_over(&owner, &kept);
        for _ in 0..4 {
            event_loop
                .dispatch(Some(Duration::ZERO), session)
                .expect("a dispatch");
        }
        (agent, kept)
    };
    for _ in 0..17 {
        let (agent, _kept) = connect(&mut session, b"bad\n");
        assert_eq!((&agent).read(&mut [0; 16]).expect("the end"), 0);
    }

    let hello = b"{\"id\":1,\"op\":\"hello\",\"version\":2}\n";
    let full: Vec<_> = (0..16).map(|_| connect(&mut session, hello)).collect();
    for (agent, _) in &full {
        assert_ne!((&*agent).read(&mut [0; 16]).expect("an answer"), 0);
    }
    let (refused, _kept) = connect(&mut session, b"");
    assert_eq!((&refused).read(&mut [0; 16]).expect("the refusal"), 0);
    served.close(&handle);
}

/// Neither the variable nor the setting makes it a public session. Run alone: its own runtime
/// directory, and the variable.
#[test]
fn agents_come_over_the_channel_alone_until_it_closes() {
    let (_dir, vars) = own_dirs();
    let mut vars: Vec<(&str, &OsStr)> = vars.iter().map(|(k, v)| (*k, v.as_os_str())).collect();
    vars.push(("KOKEWM_AGENT_CONTROL", OsStr::new("1")));
    run_alone_with(
        module_path!(),
        "agents_come_over_the_channel_alone_until_it_closes",
        &vars,
        || {
            assert!(alone_now());
            let mut event_loop: EventLoop<'static, Session> =
                EventLoop::try_new().expect("an event loop");
            let handle = event_loop.handle();
            let mut session = Session {
                fixture: Fixture::new().expect("a fixture"),
                ended: 0,
            };
            session.state_mut().agent_dedicate(Authority::Owner);
            let (owner, theirs) = pair(SocketType::SEQPACKET);
            let mut sockets = ClientSockets::listen(
                &handle,
                Some("kokewm-test-session"),
                |_: &mut Session, _| unreachable!("no client connects"),
                |_: &mut Session, _: Request| -> Response { unreachable!("no request") },
                AgentEntrance::Channel(
                    AgentChannel::from_socket(&theirs).expect("the channel"),
                    |session| session.ended += 1,
                ),
            )
            .expect("the session listens");
            assert!(sockets.dedicated());
            let public: PathBuf = sockets.ipc_path().with_added_extension("agent");
            assert!(!public.exists(), "no agent finds a socket");

            // A message without a connection is not the end.
            rustix::net::send(&owner, &[0], SendFlags::empty()).unwrap();
            let (mut agent, served) = UnixStream::pair().unwrap();
            agent
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            hand_over(&owner, &served);
            drop(served);
            agent
                .write_all(b"{\"id\":1,\"op\":\"hello\",\"version\":2}\n")
                .unwrap();
            let mut turn = |session: &mut Session| {
                for _ in 0..4 {
                    event_loop
                        .dispatch(Some(Duration::ZERO), session)
                        .expect("a dispatch");
                }
            };
            turn(&mut session);
            for on in [true, false] {
                sockets.follow_agent_control(&handle, on, session.fixture.state_mut());
                assert!(!public.exists(), "no agent finds a socket after a reload");
            }
            let mut line = String::new();
            BufReader::new(&agent).read_line(&mut line).unwrap();
            let hello: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(hello["environment"], "dedicated", "{hello}");
            line.clear();
            agent.write_all(b"{\"id\":2,\"op\":\"status\"}\n").unwrap();
            turn(&mut session);
            BufReader::new(&agent).read_line(&mut line).unwrap();
            assert!(line.contains("\"ok\":true"), "still served: {line}");
            assert_eq!(session.ended, 0);

            drop(owner);
            turn(&mut session);
            assert_eq!(session.ended, 1, "the session ends once");

            sockets.close(&handle);
            let weak = handle.downgrade();
            drop(handle);
            drop(event_loop);
            assert!(weak.expired(), "the dropped loop went with its sources");
        },
    );
}

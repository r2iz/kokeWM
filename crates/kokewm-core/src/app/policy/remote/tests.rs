// SPDX-License-Identifier: GPL-3.0-or-later
//! L1: a [`Remote`] on a real socket pair, with the test playing the host (`FakePolicy`),
//! and with the real C# default host (ignored but by scripts/check-cs.sh); times are the
//! test's.

use std::ffi::OsStr;
use std::os::fd::OwnedFd;
use std::time::Duration;

use koke_policy::FloatingPolicy;
use koke_policy::contract::ui::{UiDecoration, UiSlotKind};
use koke_policy::contract::{
    Answer, BindingAction, BindingDecl, CallbackId, Command, DecorationMode, Event, FromPolicy,
    GroupDecl, GroupId, HeadIdentity, Home, ManageHints, ManageReply, OutputInfo, OwnerKind, Point,
    PolicyOutputId, PolicyWindowId, Rect, Reply, Request, RequestKind, ToPolicy, WindowInfo,
    WindowState, World, WorldDelta,
};
use koke_policy::session::{PROTOCOL_VERSION, SessionError};
use koke_policy::wire::Encoder;
use koke_time::MonoTime;
use nix::sys::wait::{WaitStatus, waitpid};
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use super::{
    ConnectionId, Remote, RemoteError, RemoteLimits, holds_world, host_exit, world_of_version,
};
use crate::app::launch::{self, ClientEnv, Link};
use crate::app::policy::{Answered, Decision, PolicyPort, RequestId};
use crate::app::services::ProcessEnd;
use crate::app::supervisor::ExitKind;
use crate::input::binding::{BindingSpec, ModKey};
use crate::testkit::fake_policy::FakePolicy;

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

fn id(index: u32) -> PolicyWindowId {
    PolicyWindowId {
        index,
        generation: 0,
    }
}

/// A world of `serial` with the pointer at (`x`, 0) and one window titled `title`.
fn world_at(serial: u64, x: f64, title: &str) -> World {
    World {
        serial,
        outputs: Vec::new(),
        windows: vec![WindowInfo {
            id: id(1),
            app_id: "test".into(),
            title: title.into(),
            rect: Rect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 100.0,
            },
            output: None,
            state: WindowState::Normal,
            minimized: false,
            hidden_by_policy: false,
            parent: None,
            home: None,
            tag: String::new(),
            group: None,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        }],
        stack: vec![id(1)],
        window_focus: Some(id(1)),
        keyboard_owner_kind: OwnerKind::Window,
        pointer: Some(Point { x, y: 0.0 }),
        groups: Vec::new(),
    }
}

fn world(serial: u64) -> World {
    world_at(serial, 0.0, "")
}

fn manage() -> RequestKind {
    RequestKind::Manage {
        id: id(2),
        hints: ManageHints {
            app_id: String::new(),
            title: String::new(),
            parent: None,
            size: None,
            min_size: None,
            max_size: None,
            requested: WindowState::Normal,
            modal: false,
            toplevel_tag: String::new(),
            toplevel_description: String::new(),
        },
        pointer: None,
    }
}

fn binding() -> RequestKind {
    RequestKind::Binding {
        callback: CallbackId(9),
        pointer: None,
    }
}

fn placed(x: f64) -> Reply {
    Reply::Manage(ManageReply {
        x,
        y: 0.0,
        size: None,
        state: WindowState::Normal,
        focus: true,
        decoration: DecorationMode::Client,
        open: None,
        group: None,
        tiled: koke_policy::contract::TiledEdges::NONE,
    })
}

fn polled(remote: &mut Remote, ms: u64) -> Vec<Decision> {
    let mut out = Vec::new();
    remote.poll(at(ms), &mut out);
    out
}

/// A remote with a host connected at 0 ms that has not said `Hello`.
fn connected() -> (Remote, ConnectionId, FakePolicy) {
    connected_with(RemoteLimits::default())
}

fn connected_with(limits: RemoteLimits) -> (Remote, ConnectionId, FakePolicy) {
    let mut remote = Remote::new(limits);
    let (ours, fake) = FakePolicy::pair().unwrap();
    let conn = remote.connect(ours, at(0)).unwrap();
    (remote, conn, fake)
}

/// A remote whose host said `Hello` at 0 ms and read the welcome (with `world(1)`).
fn ready() -> (Remote, ConnectionId, FakePolicy) {
    let (mut remote, conn, mut fake) = connected();
    fake.hello();
    assert!(remote.readable(conn, &world(1), at(0)));
    assert_eq!(fake.pending().len(), 2, "Welcome and the world");
    assert_eq!(
        polled(&mut remote, 0),
        [Decision::Welcomed { version: 2 }],
        "a host of the second stage"
    );
    (remote, conn, fake)
}

/// The sequence number `request` sent to the host.
fn seq_of(msg: Option<ToPolicy>) -> u64 {
    match msg {
        Some(ToPolicy::Request(Request { seq, .. })) => seq,
        other => panic!("not a request: {other:?}"),
    }
}

#[test]
fn the_host_says_hello_and_gets_the_whole_world() {
    let (mut remote, conn, mut fake) = connected();
    assert!(!remote.answering(), "not before Hello");

    fake.hello();
    assert!(remote.readable(conn, &world(3), at(10)));

    assert!(remote.answering());
    assert_eq!(
        fake.pending(),
        [
            ToPolicy::Welcome {
                protocol_version: 2,
                ui_limits: None,
                declaration_limits: None,
            },
            ToPolicy::FullState(World {
                pointer: None,
                ..world(3)
            }),
        ]
    );
}

#[test]
fn a_host_that_does_not_say_hello_in_time_is_cut() {
    let (mut remote, conn, mut fake) = connected();
    assert_eq!(remote.next_deadline(), Some(at(5000)));

    assert_eq!(polled(&mut remote, 4999), []);
    assert!(remote.readable(conn, &world(1), at(4999)));
    assert_eq!(polled(&mut remote, 5000), []);

    assert!(fake.is_closed());
    assert!(!remote.readable(conn, &world(1), at(5001)));
    assert!(!remote.answering());
    assert_eq!(remote.next_deadline(), None);
}

/// A remote whose host of the second stage said `Hello` at 0 ms and read the welcome (with
/// `world(1)`).
fn ready_tier2() -> (Remote, ConnectionId, FakePolicy) {
    let (mut remote, conn, mut fake) = connected();
    fake.hello_in(2);
    assert!(remote.readable(conn, &world(1), at(0)));
    assert_eq!(
        fake.pending(),
        [
            ToPolicy::Welcome {
                protocol_version: 2,
                ui_limits: None,
                declaration_limits: None,
            },
            ToPolicy::FullState(World {
                pointer: None,
                ..world(1)
            }),
        ],
        "the world of version 2 has no pointer"
    );
    assert_eq!(polled(&mut remote, 0), [Decision::Welcomed { version: 2 }]);
    (remote, conn, fake)
}

/// ADR-022 decisions 6, 7: a session of version 2 is sent what changed in the world before a
/// request or an event, not the whole world; the pointer moving alone sends nothing, and the
/// requests that need the pointer carry it.
#[test]
fn a_session_of_version_2_is_sent_what_changed() {
    let (mut remote, _, mut fake) = ready_tier2();

    let moved = world_at(2, 50.0, "");
    let pointer = Some(Point { x: 50.0, y: 0.0 });
    let kind = RequestKind::Binding {
        callback: CallbackId(9),
        pointer,
    };
    let first = remote.request(kind.clone(), &moved, at(10));
    assert_eq!(
        fake.pending(),
        [ToPolicy::Request(Request {
            seq: first.0,
            budget_ms: 50,
            kind,
        })],
        "the pointer alone moved: no change of the world goes"
    );

    let renamed = world_at(3, 60.0, "renamed");
    remote.notify(Event::ModifiersReleased, &renamed);
    let mut window = renamed.windows[0].clone();
    window.title = "renamed".into();
    assert_eq!(
        fake.pending(),
        [
            ToPolicy::WorldDelta(WorldDelta {
                serial: 3,
                base: 1,
                windows: vec![window],
                removed: Vec::new(),
                outputs: None,
                stack: None,
                window_focus: None,
                keyboard_owner: None,
                groups: None,
            }),
            ToPolicy::Event(Event::ModifiersReleased),
        ]
    );
}

/// A host holds a world if it is, but for its serial, the one its version would be sent: of
/// every version, the whole one without its pointer, and below version 7 without what its
/// clients say of their toplevels.
#[test]
fn a_host_holds_the_world_its_version_would_be_sent() {
    type Change = fn(&mut World);
    let base = world(1);
    let changes: [(&str, Change); 23] = [
        ("nothing", |_| {}),
        ("the serial", |w| w.serial = 9),
        ("the pointer", |w| {
            w.pointer = Some(Point { x: 7.0, y: 8.0 })
        }),
        ("an output", |w| w.outputs.push(test_output())),
        ("a window's id", |w| w.windows[0].id = id(7)),
        ("a window's app id", |w| w.windows[0].app_id.push('x')),
        ("a window's title", |w| w.windows[0].title.push('x')),
        ("a window's place", |w| w.windows[0].rect.x = 5.0),
        ("a window's output", |w| {
            w.windows[0].output = Some(PolicyOutputId(3));
        }),
        ("a window's state", |w| {
            w.windows[0].state = WindowState::Maximized;
        }),
        ("a window minimized", |w| w.windows[0].minimized = true),
        ("a window hidden", |w| w.windows[0].hidden_by_policy = true),
        ("a window's parent", |w| w.windows[0].parent = Some(id(7))),
        ("a window's home", |w| {
            w.windows[0].home = Some(Home {
                head: test_output().identity,
                rect: w.windows[0].rect,
            });
        }),
        ("a window's tag", |w| w.windows[0].tag.push('x')),
        ("a window's group", |w| {
            w.windows[0].group = Some(GroupId(1))
        }),
        ("a window modal", |w| w.windows[0].modal = true),
        ("a window's client's tag", |w| {
            w.windows[0].toplevel_tag.push('x');
        }),
        ("a window's client's description", |w| {
            w.windows[0].toplevel_description.push('x');
        }),
        ("the stack", |w| w.stack.clear()),
        ("the focus", |w| w.window_focus = None),
        ("the keyboard", |w| w.keyboard_owner_kind = OwnerKind::Lock),
        ("a group", |w| {
            w.groups.push(GroupDecl {
                id: GroupId(1),
                name: "one".into(),
                output: None,
                cell: None,
            });
        }),
    ];
    for version in 1..=PROTOCOL_VERSION {
        let sent = world_of_version(&base, version);
        for (what, change) in &changes {
            let mut now = base.clone();
            change(&mut now);
            let would_be_sent = World {
                serial: sent.serial,
                ..world_of_version(&now, version)
            };
            assert_eq!(
                holds_world(&sent, &now, version),
                sent == would_be_sent,
                "{what} changed, version {version}"
            );
        }
    }
}

/// ADR-022 decision 6: a host that holds no world a change applies to asks with `Resync`, and
/// is sent the whole world; every `Resync` is answered.
#[test]
fn a_resync_is_answered_with_the_whole_world() {
    let (mut remote, conn, mut fake) = ready_tier2();
    fake.send(FromPolicy::Resync);
    fake.send(FromPolicy::Resync);
    let now = world_at(5, 7.0, "now");
    assert!(remote.readable(conn, &now, at(10)));
    let whole = World {
        pointer: None,
        ..now.clone()
    };
    assert_eq!(
        fake.pending(),
        [
            ToPolicy::FullState(whole.clone()),
            ToPolicy::FullState(whole)
        ]
    );
    remote.notify(Event::ModifiersReleased, &World { serial: 6, ..now });
    assert_eq!(
        fake.pending(),
        [ToPolicy::Event(Event::ModifiersReleased)],
        "the host holds that world now"
    );
}

/// A host that asks after it was sent changes may have lost them and answered without them; one
/// that asks again before another change lost nothing more.
#[test]
fn a_resync_after_a_change_tells_that_the_host_may_have_lost_it() {
    let (mut remote, conn, mut fake) = ready_tier2();
    let resynced = |remote: &mut Remote| {
        let decided = polled(remote, 10).into_iter();
        decided.filter(|d| *d == Decision::Resynced).count()
    };
    let resync = |remote: &mut Remote, fake: &mut FakePolicy, world: &World| {
        fake.send(FromPolicy::Resync);
        assert!(remote.readable(conn, world, at(10)));
    };
    resync(&mut remote, &mut fake, &world(1));
    assert_eq!(resynced(&mut remote), 0, "nothing was sent since the first");
    for serial in [2, 4] {
        let now = world_at(serial, 0.0, &format!("title {serial}"));
        remote.notify(Event::ModifiersReleased, &now);
        for _ in 0..3 {
            resync(&mut remote, &mut fake, &now);
        }
        assert_eq!(resynced(&mut remote), 1, "{serial}");
        remote.notify(Event::ModifiersReleased, &now);
        resync(&mut remote, &mut fake, &now);
        assert_eq!(resynced(&mut remote), 0, "{serial}: an event is no change");
    }
}

/// The world a `Resync` is answered with is the session's version's: the latest has all of it.
#[test]
fn a_resync_is_answered_in_the_sessions_version() {
    for version in 2..=PROTOCOL_VERSION {
        let (mut remote, conn, mut fake) = connected();
        fake.hello_in(version);
        assert!(remote.readable(conn, &world(1), at(0)));
        fake.pending();
        let mut now = world(2);
        now.windows[0].toplevel_tag = "settings".into();
        fake.send(FromPolicy::Resync);
        assert!(remote.readable(conn, &now, at(10)));
        let told = world_of_version(&now, version);
        assert_eq!(told.windows[0].toplevel_tag.is_empty(), version < 7);
        assert_eq!(fake.pending(), [ToPolicy::FullState(told)], "{version}");
        remote.notify(Event::ModifiersReleased, &now);
        assert_eq!(
            fake.pending(),
            [ToPolicy::Event(Event::ModifiersReleased)],
            "{version}: it holds that world"
        );
    }
}

/// k = 2 (J-273): a host of version 1 alone (M2's and M3's) is cut at its hello, welcomed in
/// nothing, as a host whose versions do not meet kokeWM's.
#[test]
fn a_host_of_version_1_alone_is_cut_at_its_hello() {
    let (mut remote, conn, mut fake) = connected();
    fake.hello_in(1);
    assert!(!remote.readable(conn, &world(1), at(0)), "cut");
    assert!(!remote.answering());
    assert!(fake.is_closed());
    assert_eq!(fake.pending(), [], "no welcome, no world");
}

/// ADR-022 decision 20: the commands a host of version 2 decided along with an answer come
/// with it, with the host's number of the request.
#[test]
fn an_answer_of_version_2_carries_the_commands_along_it() {
    let (mut remote, conn, mut fake) = ready_tier2();
    let request = remote.request(manage(), &world(1), at(0));
    let seq = seq_of(fake.recv());
    let raise = Command::Raise { id: id(1) };
    fake.send(FromPolicy::Answer(Answer {
        seq,
        reply: placed(7.0),
        along: vec![raise.clone()],
    }));
    assert!(remote.readable(conn, &world(1), at(30)));
    assert_eq!(
        polled(&mut remote, 30),
        [Decision::Reply {
            id: request,
            reply: placed(7.0),
            along: vec![raise],
            host: Some(Answered { seq, version: 2 }),
        }]
    );
}

/// What the host decided counts from when it was read: a poll for an earlier time does
/// not give it out.
#[test]
fn an_answer_counts_from_when_it_was_read() {
    let (mut remote, conn, mut fake) = ready();
    let request = remote.request(manage(), &world(1), at(0));
    let seq = seq_of(fake.recv());
    fake.send(FromPolicy::Answer(Answer {
        seq,
        reply: placed(7.0),
        along: Vec::new(),
    }));
    let raise = Command::Raise { id: id(1) };
    fake.send(FromPolicy::Commands(vec![raise.clone()]));

    assert!(remote.readable(conn, &world(1), at(30)));

    assert_eq!(polled(&mut remote, 29), []);
    assert_eq!(remote.next_deadline(), Some(at(30)));
    assert_eq!(
        polled(&mut remote, 30),
        [
            Decision::Reply {
                id: request,
                reply: placed(7.0),
                along: Vec::new(),
                host: Some(Answered { seq, version: 2 }),
            },
            Decision::Commands {
                commands: vec![raise],
                version: 2
            },
        ]
    );
}

/// An answer read after its request's deadline is dropped (the failover answered in the
/// host's stead then).
#[test]
fn an_answer_read_after_its_deadline_is_dropped() {
    let (mut remote, conn, mut fake) = ready();
    remote.request(manage(), &world(1), at(0));
    let seq = seq_of(fake.recv());
    fake.send(FromPolicy::Answer(Answer {
        seq,
        reply: placed(7.0),
        along: Vec::new(),
    }));

    assert!(remote.readable(conn, &world(1), at(101)));

    assert_eq!(
        polled(&mut remote, 200),
        [Decision::Dropped { seq }],
        "the host is told"
    );
    assert!(remote.answering(), "one miss is not three");
}

#[test]
fn three_missed_deadlines_in_a_row_cut_the_host() {
    let (mut remote, _, mut fake) = ready();
    for n in 0..3 {
        remote.request(binding(), &world(1), at(n * 10));
    }

    assert_eq!(remote.next_deadline(), Some(at(50)));
    assert_eq!(polled(&mut remote, 69), []);
    assert!(remote.answering(), "two misses");
    assert_eq!(polled(&mut remote, 70), []);

    assert!(!remote.answering());
    assert!(fake.is_closed());
}

#[test]
fn pings_go_every_second_and_a_host_that_answers_none_of_three_is_cut() {
    let (mut remote, conn, mut fake) = ready();
    assert_eq!(remote.next_deadline(), Some(at(1000)));

    assert_eq!(polled(&mut remote, 1000), []);
    let Some(ToPolicy::Ping { nonce }) = fake.recv() else {
        panic!("a ping");
    };
    fake.send(FromPolicy::Pong { nonce });
    assert!(remote.readable(conn, &world(1), at(1500)));

    for ms in [2000, 3000, 4000] {
        assert_eq!(remote.next_deadline(), Some(at(ms)));
        polled(&mut remote, ms);
        assert!(remote.answering(), "{ms} ms");
        assert!(matches!(fake.recv(), Some(ToPolicy::Ping { .. })));
    }
    polled(&mut remote, 5000);

    assert!(!remote.answering(), "three pings unanswered");
    assert!(fake.is_closed());
}

#[test]
fn a_host_that_does_not_read_is_cut() {
    let limits = RemoteLimits {
        unread: 64 * 1024,
        ..RemoteLimits::default()
    };
    let mut remote = Remote::new(limits);
    let (ours, mut fake) = FakePolicy::pair().unwrap();
    fake.shrink_buffers(&ours);
    let conn = remote.connect(ours, at(0)).unwrap();
    fake.hello();
    assert!(remote.readable(conn, &world(1), at(0)));

    let mut sent = 0;
    let mut bytes = 0;
    while remote.answering() {
        assert!(sent < 1000, "never cut");
        sent += 1;
        let title = format!("{sent:04}{}", "t".repeat(1020));
        let world = world_at(sent, sent as f64, &title);
        for msg in [
            ToPolicy::FullState(world.clone()),
            ToPolicy::Event(Event::ModifiersReleased),
        ] {
            bytes += Encoder::default().encode(msg).unwrap().len();
        }
        remote.notify(Event::ModifiersReleased, &world);
    }

    assert!(
        bytes > limits.unread,
        "cut before the cap: after {bytes} bytes"
    );
    assert!(!remote.readable(conn, &world(1), at(1)));
    assert!(fake.is_closed());
}

/// What the host does not take at once waits, and goes when it reads (the loop calls
/// `writable` then), in order.
#[test]
fn what_waits_for_the_host_goes_when_it_reads() {
    let mut remote = Remote::new(RemoteLimits::default());
    let (ours, mut fake) = FakePolicy::pair().unwrap();
    fake.shrink_buffers(&ours);
    let conn = remote.connect(ours, at(0)).unwrap();
    fake.hello();
    assert!(remote.readable(conn, &world(1), at(0)));
    let title = "t".repeat(1024);
    for n in 0..100 {
        remote.notify(
            Event::ModifiersReleased,
            &world_at(n + 2, n as f64 + 1.0, &format!("{n:04}{title}")),
        );
    }
    // The whole world after the welcome, then what changed before each event.

    let mut received = Vec::new();
    for _ in 0..100_000 {
        received.extend(fake.pending());
        if received.len() >= 2 + 200 {
            break;
        }
        assert!(remote.writable(conn));
    }

    assert_eq!(received.len(), 2 + 200);
    let serials: Vec<u64> = received
        .iter()
        .filter_map(|msg| match msg {
            ToPolicy::FullState(world) => Some(world.serial),
            ToPolicy::WorldDelta(delta) => Some(delta.serial),
            _ => None,
        })
        .collect();
    assert_eq!(serials, (1..102).collect::<Vec<_>>(), "in order");
}

#[test]
fn a_second_connection_is_refused() {
    let (mut remote, _, _fake) = ready();
    let (ours, _other) = FakePolicy::pair().unwrap();
    assert!(matches!(
        remote.connect(ours, at(1)),
        Err(RemoteError::Session(SessionError::Busy))
    ));
}

#[test]
fn a_host_that_breaks_the_order_of_the_session_is_cut() {
    let (mut remote, conn, mut fake) = connected();
    fake.send(FromPolicy::Commands(Vec::new()));

    assert!(!remote.readable(conn, &world(1), at(1)));
    assert!(fake.is_closed());

    let (mut remote, conn, mut fake) = ready();
    fake.hello();
    assert!(!remote.readable(conn, &world(1), at(1)), "a second hello");
    assert!(fake.is_closed());
}

/// The host closing its end, or its process exiting, ends the connection; a new
/// connection gets the whole world again, and new request numbers.
#[test]
fn a_new_connection_gets_the_whole_world_again() {
    let (mut remote, conn, fake) = ready();
    let first = remote.request(binding(), &world(1), at(0));
    drop(fake);
    assert!(!remote.readable(conn, &world(1), at(1)));
    assert!(!remote.answering());
    assert_eq!(
        polled(&mut remote, 100),
        [],
        "nothing for the request it left"
    );

    let (ours, mut fake) = FakePolicy::pair().unwrap();
    let second_id = remote.connect(ours, at(200)).unwrap();
    assert_ne!(second_id, conn);
    fake.hello();
    assert!(remote.readable(second_id, &world(1), at(200)));
    assert_eq!(
        fake.pending()[1],
        ToPolicy::FullState(World {
            pointer: None,
            ..world(1)
        })
    );
    let second = remote.request(binding(), &world(1), at(210));
    assert_ne!(second, first);
    assert!(
        !remote.readable(conn, &world(1), at(210)),
        "the old id is gone"
    );

    remote.close(second_id);
    assert!(fake.is_closed());
    assert!(!remote.answering());
    assert!(!remote.writable(second_id));
}

/// The numbers of requests are the host's to answer under: an answer to no request is
/// dropped, and the connection goes on.
#[test]
fn an_answer_to_no_request_is_dropped() {
    let (mut remote, conn, mut fake) = ready();
    fake.send(FromPolicy::Answer(Answer {
        seq: 77,
        reply: placed(1.0),
        along: Vec::new(),
    }));
    assert!(remote.readable(conn, &world(1), at(1)));
    assert_eq!(polled(&mut remote, 1), [Decision::Dropped { seq: 77 }]);
    assert!(remote.answering());
}

/// The policy host's exits as its supervisor reads them (m3-plan 4.5's table).
#[test]
fn the_host_exits_mean_what_the_table_says() {
    let end = |status, asked| ProcessEnd { status, asked };
    for (status, asked, kind) in [
        (Some(0), true, ExitKind::Clean),
        (Some(0), false, ExitKind::Failed),
        (Some(1), true, ExitKind::Failed),
        (Some(2), false, ExitKind::Failed),
        (Some(75), false, ExitKind::RestartWanted),
        (Some(75), true, ExitKind::RestartWanted),
        (Some(143), true, ExitKind::Failed),
        (None, true, ExitKind::Failed),
        (None, false, ExitKind::Failed),
    ] {
        assert_eq!(
            host_exit(end(status, asked)),
            kind,
            "{status:?}, asked: {asked}"
        );
    }
}

/// The variable that names the C# default host's dll for
/// [`the_csharp_default_host_serves_a_session`].
const CSHARP_HOST: &str = "KOKE_TEST_POLICY_HOST";

/// Waits for `fd` to be readable, 20 s at most.
fn wait_readable(fd: &OwnedFd) {
    let mut fds = [PollFd::new(fd, PollFlags::IN)];
    let patience = Timespec {
        tv_sec: 20,
        tv_nsec: 0,
    };
    assert_eq!(poll(&mut fds, Some(&patience)).unwrap(), 1, "nothing came");
}

/// Reads what the host sent until `done` holds, the host's times in steps of a
/// millisecond from `ms`.
fn read_until(
    remote: &mut Remote,
    conn: ConnectionId,
    watch: &OwnedFd,
    world: &World,
    ms: &mut u64,
    mut done: impl FnMut(&mut Remote, u64) -> bool,
) {
    for _ in 0..100 {
        wait_readable(watch);
        *ms += 1;
        assert!(remote.readable(conn, world, at(*ms)), "the host went");
        if done(remote, *ms) {
            return;
        }
    }
    panic!("the host never got there");
}

/// The default C# host (policy/Koke.Policy.Default, which scripts/check-cs.sh builds and
/// names in `KOKE_TEST_POLICY_HOST`), started as kokeWM starts it, connected to a [`Remote`]
/// (the test's times are its own: a slow start of .NET is no missed handshake), with the
/// compositor's end of its channel to wait on.
fn start_csharp_host() -> (launch::Started, Remote, ConnectionId, OwnedFd) {
    let dll = std::env::var(CSHARP_HOST).expect("KOKE_TEST_POLICY_HOST names the host's dll");
    let mut env = ClientEnv::from_host(std::env::vars_os(), OsStr::new("kokewm-test-absent"));
    // .NET's diagnostics would make a socket in the temporary directory.
    env.set("DOTNET_EnableDiagnostics", "0");
    if let Some(tmp) = std::env::var_os("TMPDIR") {
        env.set("TMPDIR", tmp);
    }
    let argv = ["dotnet".to_owned(), dll];
    let mut started = launch::start(&argv, &env, Link::Channel(super::POLICY_FD_ENV)).unwrap();
    let stream = started.socket.take().unwrap();
    let watch = OwnedFd::from(stream.try_clone().unwrap());
    let mut remote = Remote::new(RemoteLimits::default());
    let conn = remote.connect(stream, at(0)).unwrap();
    (started, remote, conn, watch)
}

/// An output at the origin, 1920 × 1080, whose usable part leaves out a panel.
fn test_output() -> OutputInfo {
    OutputInfo {
        id: PolicyOutputId(1),
        identity: HeadIdentity {
            make: "test".into(),
            model: "test".into(),
            serial: String::new(),
            connector: "TEST-1".into(),
        },
        rect: Rect {
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
        },
        usable: Rect {
            x: 100.0,
            y: 50.0,
            width: 1820.0,
            height: 1030.0,
        },
        scale: 1.0,
        powered: true,
        active_group: None,
    }
}

/// The default C# host says hello over its channel, speaks the contract's stage 8, opens with
/// kokeWM's declarations reset and its own in one batch (its key bindings, FloatingPolicy's among
/// them but Mod+Up and Mod+Down, which are its grid's, its snap zones, its groups), places a new window at the top left of the first output's
/// usable area, answers a binding it did not declare with nothing, keeps answering pings, and
/// exits 0 once kokeWM closes the connection.
#[test]
#[ignore = "needs the C# host: scripts/check-cs.sh builds it and runs this test"]
fn the_csharp_default_host_serves_a_session() {
    let (started, mut remote, conn, watch) = start_csharp_host();
    let mut world = world(1);
    world.outputs.push(test_output());
    let mut ms = 0;
    let mut decided = Vec::new();
    read_until(&mut remote, conn, &watch, &world, &mut ms, |r, now| {
        r.poll(at(now), &mut decided);
        opening(&decided).is_some()
    });
    assert_eq!(decided[0], Decision::Welcomed { version: 8 });
    let opening = opening(&decided).expect("an opening");
    assert_eq!(opening[0], Command::ResetDeclarations);
    let declared = bindings(&opening);
    for decl in FloatingPolicy::bindings() {
        if decl.spec.starts_with("Ctrl+Mod+") {
            // FloatingPolicy's switch of groups is the host's workspaces' here.
            continue;
        }
        if decl.spec == "Mod+Up" || decl.spec == "Mod+Down" {
            // Its maximize and restore are the host's grid's, with their crossfade (E11).
            assert!(
                declared
                    .iter()
                    .any(|d| d.spec == decl.spec && matches!(d.action, BindingAction::Callback(_))),
                "{} is the grid's in {declared:?}",
                decl.spec
            );
            continue;
        }
        assert!(declared.contains(&decl), "{decl:?} in {declared:?}");
    }
    assert!(
        opening
            .iter()
            .any(|c| matches!(c, Command::DeclareSnapZones(zones) if zones.len() == 7)),
        "Wayfire's zones: {opening:?}"
    );
    // The default package's decoration (m6-plan K6), for every window, its one and last slot.
    let decorations: Vec<&UiDecoration> = opening
        .iter()
        .filter_map(|c| match c {
            Command::UiDeclare(declare) => declare
                .kind
                .as_ref()
                .map(|UiSlotKind::Decoration(decoration)| decoration),
            _ => None,
        })
        .collect();
    assert!(
        matches!(decorations[..], [d] if d.default_package && d.window_match.is_none()),
        "the default package's decoration: {decorations:?}"
    );
    let world = applied(world, opening);
    assert_eq!(world.groups.len(), 12, "4 x 3 on the one output");

    let manage = remote.request(manage(), &world, at(ms));
    let undeclared = RequestKind::Binding {
        callback: CallbackId(99),
        pointer: None,
    };
    let binding = remote.request(undeclared, &world, at(ms));
    let mut decided = Vec::new();
    read_until(&mut remote, conn, &watch, &world, &mut ms, |r, now| {
        r.poll(at(now), &mut decided);
        decided
            .iter()
            .filter(|d| matches!(d, Decision::Reply { .. }))
            .count()
            == 2
    });
    let replies: Vec<(RequestId, Reply)> = decided
        .into_iter()
        .filter_map(|decision| match decision {
            Decision::Reply { id, reply, .. } => Some((id, reply)),
            _ => None,
        })
        .collect();
    assert_eq!(
        replies,
        [
            (
                manage,
                Reply::Manage(ManageReply {
                    x: 100.0,
                    y: 50.0,
                    size: None,
                    state: WindowState::Normal,
                    focus: true,
                    decoration: DecorationMode::Client,
                    open: None,
                    group: None,
                    tiled: koke_policy::contract::TiledEdges::NONE
                })
            ),
            (binding, Reply::Commands(Vec::new())),
        ]
    );

    for second in 1..=4 {
        // A second after the latest ping (the first, after the hello).
        ms = 1000 * second + 200;
        remote.poll(at(ms), &mut Vec::new());
        read_until(&mut remote, conn, &watch, &world, &mut ms, |_, _| true);
    }
    assert!(remote.answering(), "it answered every ping");

    remote.close(conn);
    assert_eq!(
        waitpid(started.pid, None).unwrap(),
        WaitStatus::Exited(started.pid, 0)
    );
}

/// The commands of the host's opening batch, once it came (the one that resets kokeWM's
/// declarations).
fn opening(decided: &[Decision]) -> Option<Vec<Command>> {
    decided.iter().find_map(|d| match d {
        Decision::Commands { commands, .. }
            if commands.first() == Some(&Command::ResetDeclarations) =>
        {
            Some(commands.clone())
        }
        _ => None,
    })
}

/// The bindings `commands` declare.
fn bindings(commands: &[Command]) -> Vec<BindingDecl> {
    commands
        .iter()
        .find_map(|c| match c {
            Command::SetBindings(declared) => Some(declared.clone()),
            _ => None,
        })
        .expect("the host declares its bindings")
}

/// `world` as kokeWM leaves it after `commands`, one batch of a host of stage 8 (the stage
/// `start_csharp_host`'s session chooses; its opening declares the default
/// package since M7's E4): kokeWM's check takes every command, and the groups,
/// the windows' groups and tags, the outputs' groups and the focus are as the batch leaves them
/// (and the groups kokeWM moves).
fn applied(mut world: World, commands: Vec<Command>) -> World {
    let bundle = koke_policy::bundle::check(commands, &world, 8);
    assert_eq!(bundle.refused, [], "kokeWM takes every command");
    assert_eq!(
        bundle.declarations_refused(),
        [],
        "kokeWM takes every declaration"
    );
    if let Some(groups) = bundle.declared.groups {
        world.groups = groups;
    }
    for command in bundle.commands {
        match command.into_inner() {
            Command::SetGroup { id, group } => {
                world
                    .windows
                    .iter_mut()
                    .find(|w| w.id == id)
                    .expect("a window")
                    .group = group;
            }
            Command::ActivateGroup { output, group, .. } => {
                world
                    .outputs
                    .iter_mut()
                    .find(|o| o.id == output)
                    .expect("an output")
                    .active_group = Some(group);
            }
            Command::SetTag { id, tag } => {
                world
                    .windows
                    .iter_mut()
                    .find(|w| w.id == id)
                    .expect("a window")
                    .tag = tag;
            }
            Command::SetVisible { id, visible } => {
                world
                    .windows
                    .iter_mut()
                    .find(|w| w.id == id)
                    .expect("a window")
                    .hidden_by_policy = !visible;
            }
            Command::Focus { id } => world.window_focus = Some(id),
            _ => {}
        }
    }
    for group_move in bundle.moves {
        match group_move {
            koke_policy::groups::GroupMove::Window { id, group } => {
                world
                    .windows
                    .iter_mut()
                    .find(|w| w.id == id)
                    .expect("a window")
                    .group = group;
            }
            koke_policy::groups::GroupMove::Output { id, group } => {
                world
                    .outputs
                    .iter_mut()
                    .find(|o| o.id == id)
                    .expect("an output")
                    .active_group = group;
            }
        }
    }
    let focused_hidden = world.window_focus.is_some_and(|focus| {
        world
            .windows
            .iter()
            .find(|w| w.id == focus)
            .is_some_and(|w| koke_policy::tier::hidden_by_group(&world, w))
    });
    if focused_hidden {
        world.window_focus = None;
    }
    world.serial += 1;
    world
}

/// The C# host's commands on the keys it bound to `callback`, pressed on `world`; kokeWM's
/// check accepts each of them.
fn press(
    remote: &mut Remote,
    conn: ConnectionId,
    watch: &OwnedFd,
    world: &World,
    ms: &mut u64,
    callback: CallbackId,
) -> Vec<Command> {
    let asked = remote.request(
        RequestKind::Binding {
            callback,
            pointer: None,
        },
        world,
        at(*ms),
    );
    let mut decided = Vec::new();
    read_until(remote, conn, watch, world, ms, |r, now| {
        r.poll(at(now), &mut decided);
        !decided.is_empty()
    });
    let [
        Decision::Reply {
            id,
            reply: Reply::Commands(commands),
            ..
        },
    ] = decided.as_slice()
    else {
        panic!("the host answers the binding with commands alone: {decided:?}");
    };
    assert_eq!(*id, asked);
    for command in commands {
        if let Err(e) = koke_policy::check::command(command.clone(), world) {
            panic!("kokeWM refuses {command:?}: {e}");
        }
    }
    commands.clone()
}

/// The C# default host's workspaces as kokeWM's groups (stage 2; m2-plan W6, decision 6 (a);
/// ADR-022 decision 10): it declares a grid of 4 x 3 groups for the output, Ctrl+Mod+Right shows
/// the next group (the windows' group is hidden) and Ctrl+Mod+Left the first again with the
/// focus on its front window, and Ctrl+Shift+Mod+Right takes the focused window along; each
/// window is tagged with its workspace too, and a host that starts again finds the groups in the
/// world; kokeWM's check accepts every command.
#[test]
#[ignore = "needs the C# host: scripts/check-cs.sh builds it and runs this test"]
fn the_csharp_default_host_switches_workspaces() {
    let (started, mut remote, conn, watch) = start_csharp_host();
    let mut world = world(1);
    world.outputs.push(test_output());
    world.pointer = Some(Point { x: 10.0, y: 10.0 });
    world.windows[0].output = Some(PolicyOutputId(1));
    let mut second = world.windows[0].clone();
    second.id = id(2);
    second.rect.x = 200.0;
    world.windows.push(second);
    world.stack = vec![id(1), id(2)];
    let mut ms = 0;
    let mut decided = Vec::new();
    read_until(&mut remote, conn, &watch, &world, &mut ms, |r, now| {
        r.poll(at(now), &mut decided);
        opening(&decided).is_some()
    });
    let opening_commands = opening(&decided).expect("an opening");
    let declared = bindings(&opening_commands);
    let callback = |keys: &str| match declared.iter().find(|d| d.spec == keys) {
        Some(BindingDecl {
            action: BindingAction::Callback(callback),
            ..
        }) => *callback,
        other => panic!("{keys} is bound to {other:?}"),
    };
    for decl in &declared {
        if let Err(e) = BindingSpec::parse(&decl.spec, ModKey::Super) {
            panic!("kokeWM cannot read the keys {}: {e}", decl.spec);
        }
    }
    world = applied(world, opening_commands);
    let cell = |world: &World, column: u32, row: u32| {
        world
            .groups
            .iter()
            .find(|g| g.cell == Some(koke_policy::contract::GridCell { column, row }))
            .map(|g| g.id)
            .expect("a group of the grid")
    };
    let shown = |world: &World| world.outputs[0].active_group;
    let tags =
        |world: &World| -> Vec<String> { world.windows.iter().map(|w| w.tag.clone()).collect() };
    assert_eq!(shown(&world), Some(cell(&world, 0, 0)));
    assert_eq!(tags(&world), ["ws=0,0", "ws=0,0"]);

    let commands = press(
        &mut remote,
        conn,
        &watch,
        &world,
        &mut ms,
        callback("Ctrl+Mod+Right"),
    );
    world = applied(world, commands);
    assert_eq!(shown(&world), Some(cell(&world, 1, 0)));
    assert!(
        world
            .windows
            .iter()
            .all(|w| koke_policy::tier::hidden_by_group(&world, w)),
        "their group is not shown"
    );
    world.window_focus = None;

    let commands = press(
        &mut remote,
        conn,
        &watch,
        &world,
        &mut ms,
        callback("Ctrl+Mod+Left"),
    );
    assert!(
        commands.contains(&Command::Focus { id: id(1) }),
        "{commands:?}"
    );
    world = applied(world, commands);
    assert_eq!(shown(&world), Some(cell(&world, 0, 0)));

    let commands = press(
        &mut remote,
        conn,
        &watch,
        &world,
        &mut ms,
        callback("Ctrl+Shift+Mod+Right"),
    );
    world = applied(world, commands);
    assert_eq!(shown(&world), Some(cell(&world, 1, 0)));
    assert_eq!(
        world.windows[0].group,
        Some(cell(&world, 1, 0)),
        "window 1 goes along"
    );
    assert_eq!(tags(&world), ["ws=1,0", "ws=0,0"]);

    remote.close(conn);
    assert_eq!(
        waitpid(started.pid, None).unwrap(),
        WaitStatus::Exited(started.pid, 0)
    );

    let (started, mut remote, conn, watch) = start_csharp_host();
    let mut ms = 0;
    let mut decided = Vec::new();
    read_until(&mut remote, conn, &watch, &world, &mut ms, |r, now| {
        r.poll(at(now), &mut decided);
        opening(&decided).is_some()
    });
    let opening_commands = opening(&decided).expect("an opening");
    let declared = bindings(&opening_commands);
    world = applied(world, opening_commands);
    assert_eq!(
        shown(&world),
        Some(cell(&world, 1, 0)),
        "the restarted host keeps the groups"
    );
    let left = match declared.iter().find(|d| d.spec == "Ctrl+Mod+Left") {
        Some(BindingDecl {
            action: BindingAction::Callback(callback),
            ..
        }) => *callback,
        other => panic!("Ctrl+Mod+Left is bound to {other:?}"),
    };
    let commands = press(&mut remote, conn, &watch, &world, &mut ms, left);
    assert!(
        commands.contains(&Command::Focus { id: id(2) }),
        "{commands:?}"
    );
    world = applied(world, commands);
    assert_eq!(shown(&world), Some(cell(&world, 0, 0)));

    remote.close(conn);
    assert_eq!(
        waitpid(started.pid, None).unwrap(),
        WaitStatus::Exited(started.pid, 0)
    );
}

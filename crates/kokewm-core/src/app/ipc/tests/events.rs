// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan 5 章 I2): the event subscriptions on a fixture's state: one event of each
//! kind from its source, no title in what a subscriber reads, the census at zero once a
//! subscriber's client hangs up, an overflow after a partial write into a small send buffer,
//! and many clients that subscribe and never read.

use std::os::unix::net::UnixStream;
use std::time::Duration;

use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
use koke_ipc::event::{
    CaptureState, ConfigState, Event, EventKind, GroupInfo, OutputBlurState, OutputGroup,
    PolicyState, ToplevelInfo,
};
use koke_ipc::{ErrorCode, LineCodec, QueueLimits, Received, Request, Response, SubscriberLimits};
use rustix::process::getuid;

use super::stream::StreamClient;
use super::{Served, ask, runtime_dir, serve, served};
use crate::app::census_keys::IPC_SUBSCRIBERS;
use crate::app::deferred::AppData;
use crate::app::ipc::publish_events;
use crate::app::ipc::subscriptions::{ConnectionKey, Subscriptions};
use crate::testkit::client::{ClientToplevel, TestClient};
use crate::testkit::fixture::Fixture;
use crate::wm::groups::{GroupId, GroupSpec};

/// A title no subscriber may read (m3-plan 3.51).
const MARKER: &str = "kokewm-l2-title-marker-9c42";

/// What a loop iteration ends with: the published lists brought up to date, then the
/// subscribers told.
fn iterate(served: &mut Served) {
    served.state_mut().refresh_published();
    publish_events(served);
}

/// A subscriber of `kinds` on a socket pair of its own (the server's end handed to the
/// state's subscriptions as a connection's), told its first snapshot.
fn subscribe(served: &mut Served, kinds: &[EventKind]) -> StreamClient {
    let (server, client) = UnixStream::pair().expect("a socket pair");
    server.set_nonblocking(true).expect("non-blocking");
    served
        .state_mut()
        .ipc_events
        .subscribe(ConnectionKey::next(), kinds, &server)
        .expect("subscribed");
    let mut client = StreamClient::new(client);
    iterate(served);
    client.read_all();
    assert_eq!(client.syncs().len(), 1, "the first snapshot");
    // The subscriptions hold a copy of the server's end.
    drop(server);
    client
}

/// The events `client` read since it was last asked.
fn heard(client: &mut StreamClient, served: &mut Served) -> Vec<Event> {
    iterate(served);
    client.read_all();
    let events: Vec<Event> = client.events().into_iter().cloned().collect();
    client.received.clear();
    events
}

fn map(
    fixture: &mut Fixture,
    client: &mut TestClient,
    app_id: &str,
    title: &str,
) -> ClientToplevel {
    fixture
        .map_toplevel_with(client, crate::testkit::client::ShmContents::Zero, |c, t| {
            c.set_app_id(t, app_id)?;
            c.set_title(t, title)
        })
        .expect("mapped")
}

#[test]
fn outputs_are_heard() {
    let mut served = served(Fixture::two_outputs().unwrap());
    let mut client = subscribe(&mut served, &[EventKind::Outputs]);
    let names: Vec<&str> = client.syncs()[0]
        .outputs
        .as_ref()
        .unwrap()
        .iter()
        .map(|o| o.name.as_str())
        .collect();
    assert_eq!(names, ["fixture-1", "fixture-2"]);
    client.received.clear();

    let first = served.fixture.output_ids()[0];
    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::new(1920, 1200).unwrap(),
        Scale120::from_wire(240).unwrap(),
        Transform::Normal,
    )
    .unwrap();
    served.fixture.change_output_of(first, frame);
    let second = served.fixture.output_ids()[1];
    served.fixture.remove_output(second);

    match heard(&mut client, &mut served).as_slice() {
        [Event::OutputRemoved { name }, Event::OutputChanged(output)] => {
            assert_eq!(name, "fixture-2");
            assert_eq!(
                (
                    output.name.as_str(),
                    output.scale,
                    output.width,
                    output.enabled
                ),
                ("fixture-1", 2.0, 960, true)
            );
        }
        other => panic!("{other:?}"),
    }
}

/// The toplevels and the focus, never a title.
#[test]
fn toplevels_and_the_focus_are_heard_without_their_titles() {
    let mut served = served(Fixture::new().unwrap());
    let mut toplevels = subscribe(&mut served, &[EventKind::Toplevels]);
    let mut focus = subscribe(&mut served, &[EventKind::Focus]);
    let mut app = served.fixture.connect().unwrap();

    let foot = map(&mut served.fixture, &mut app, "foot", MARKER);
    let added = heard(&mut toplevels, &mut served);
    let [
        Event::ToplevelAdded(ToplevelInfo {
            id,
            app_id,
            output,
            state,
        }),
    ] = added.as_slice()
    else {
        panic!("{added:?}");
    };
    assert_eq!(
        (app_id.as_str(), output.as_deref(), state.as_slice()),
        (
            "foot",
            Some("fixture-1"),
            ["activated".to_owned()].as_slice()
        )
    );
    let focused = heard(&mut focus, &mut served);
    assert!(
        matches!(focused.as_slice(), [Event::Focus(f)] if f.toplevel.as_ref() == Some(id)
            && f.output.as_deref() == Some("fixture-1")),
        "{focused:?}"
    );

    app.unmap(foot).unwrap();
    served.fixture.roundtrip(&mut app).unwrap();
    assert_eq!(
        heard(&mut toplevels, &mut served),
        [Event::ToplevelRemoved { id: id.clone() }]
    );
    let all = [&toplevels.bytes, &focus.bytes];
    for bytes in all {
        let text = String::from_utf8_lossy(bytes);
        assert!(!text.contains(MARKER), "a title reached a subscriber");
        assert!(!text.contains("\"title\""), "a title field");
    }
}

#[test]
fn groups_are_heard() {
    let mut served = served(Fixture::new().unwrap());
    let mut client = subscribe(&mut served, &[EventKind::Groups]);
    served.state_mut().windows.declare_groups(vec![
        GroupSpec {
            id: GroupId(1),
            name: "web".into(),
            head: None,
            cell: Some((0, 0)),
        },
        GroupSpec {
            id: GroupId(2),
            name: String::new(),
            head: None,
            cell: Some((1, 0)),
        },
    ]);
    let events = heard(&mut client, &mut served);
    let [Event::Groups(groups)] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(
        groups.groups,
        [
            GroupInfo {
                id: 1,
                name: "web".into(),
                output: None
            },
            GroupInfo {
                id: 2,
                name: String::new(),
                output: None
            },
        ]
    );
    let output = served.fixture.output_id();
    let shown = served.state_mut().windows.shown_group(output);
    assert_eq!(
        groups.current,
        shown
            .map(|group| OutputGroup {
                output: "fixture-1".into(),
                group: group.0,
            })
            .into_iter()
            .collect::<Vec<_>>()
    );
}

#[test]
fn captures_are_heard() {
    let mut served = served(Fixture::new().unwrap());
    let mut client = subscribe(&mut served, &[EventKind::Capture]);
    let mut grim = served.fixture.connect().unwrap();
    let capture = grim.capture_output("fixture-1", false).unwrap();
    served.fixture.settle(&mut [&mut grim]).unwrap();
    assert_eq!(
        heard(&mut client, &mut served),
        [Event::Capture(CaptureState {
            active: true,
            sessions: 1
        })]
    );
    grim.destroy_capture(capture);
    served.fixture.settle(&mut [&mut grim]).unwrap();
    assert_eq!(
        heard(&mut client, &mut served),
        [Event::Capture(CaptureState {
            active: false,
            sessions: 0
        })]
    );
}

#[test]
fn the_policy_host_is_heard() {
    let mut served = served(Fixture::new().unwrap());
    let mut client = subscribe(&mut served, &[EventKind::Policy]);
    assert_eq!(
        client.syncs()[0].policy,
        Some(PolicyState {
            host: "failover".into(),
            stage: None
        })
    );
    served.state_mut().toggle_policy_fallback();
    assert_eq!(
        heard(&mut client, &mut served),
        [Event::Policy(PolicyState {
            host: "evacuated".into(),
            stage: None
        })]
    );
    served.state_mut().toggle_policy_fallback();
    served.state_mut().policy_given_up();
    assert_eq!(
        heard(&mut client, &mut served),
        [Event::Policy(PolicyState {
            host: "give_up".into(),
            stage: None
        })]
    );
}

/// Each reload is an event, even one with the result of the one before.
#[test]
fn each_configuration_reload_is_heard() {
    let mut served = served(Fixture::new().unwrap());
    let mut client = subscribe(&mut served, &[EventKind::Config]);
    let refused = Event::Config(ConfigState {
        applied: false,
        message: "kokeWM runs without a configuration directory".into(),
    });
    assert!(served.state_mut().reload_config().is_err());
    assert_eq!(
        heard(&mut client, &mut served).as_slice(),
        std::slice::from_ref(&refused)
    );
    assert!(served.state_mut().reload_config().is_err());
    assert!(served.state_mut().reload_config().is_err());
    assert_eq!(heard(&mut client, &mut served), [refused]);
}

#[test]
fn effects_are_heard() {
    use crate::app::effects::Effect;
    use crate::app::trial::{BuildId, TrialPlace, Trials};

    let mut served = served(Fixture::new().unwrap());
    let mut client = subscribe(&mut served, &[EventKind::Effects]);
    let dir = tempfile::tempdir().unwrap();
    served.state_mut().start_effects(Trials::open(TrialPlace {
        state: Some(dir.path()),
        bypass: false,
        build: BuildId::of("b1", || Err(std::io::ErrorKind::NotFound.into())),
    }));
    assert!(
        served
            .state_mut()
            .effects_mut()
            .admit(Effect::Zap, koke_time::MonoTime::ORIGIN)
    );
    served.state_mut().effects_mut().device_lost();
    let events = heard(&mut client, &mut served);
    let quarantined: Vec<&str> = events
        .iter()
        .filter_map(|event| match event {
            Event::Effect(effect) if effect.trial == "quarantined" => Some(effect.name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(quarantined, ["zap"], "{events:?}");
}

/// ADR-031 decision 40 (I4): an output whose blur falls back to its tint is heard by the
/// effects' subscribers, from the effects' blur watch, by its connector name and why.
#[test]
fn an_outputs_blur_that_falls_back_is_heard() {
    let mut served = served(Fixture::new().unwrap());
    let (output, name) = {
        let state = served.state_mut();
        let (id, entry) = state.outputs.iter().next().expect("an output");
        (id, entry.identity.connector.clone())
    };
    let mut client = subscribe(&mut served, &[EventKind::Effects]);
    let now = koke_time::Clock::now(&served.state_mut().clock);
    served
        .state_mut()
        .effects_mut()
        .blur_allocation_failed(output, now);
    let events = heard(&mut client, &mut served);
    let blur: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            Event::Blur { outputs } => Some(outputs.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        blur,
        [vec![OutputBlurState {
            output: name,
            state: "fallback".into(),
            reason: Some("allocation".into()),
        }]],
        "{events:?}"
    );
    assert_eq!(heard(&mut client, &mut served), [], "once");
}

/// m6-plan 3 の 43: a client that subscribed and hung up is dropped, and the census has no
/// subscriber left; the server goes on answering.
#[test]
fn a_subscriber_that_hangs_up_leaves_the_census_at_zero() {
    let dir = runtime_dir();
    let (mut event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    let mut served = served(Fixture::new().unwrap());
    let mut client = StreamClient::new(UnixStream::connect(server.path()).unwrap());
    write(&mut client.stream, &Request::Subscribe { events: vec![] });
    pump(&mut event_loop, &mut served, |_| false, 5);
    client.read_all();
    assert_eq!(client.syncs().len(), 1);
    assert_eq!(served.fixture.census().count(IPC_SUBSCRIBERS), 1);

    drop(client);
    pump(
        &mut event_loop,
        &mut served,
        |served| served.fixture.census().count(IPC_SUBSCRIBERS) == 0,
        50,
    );
    let census = served.fixture.census();
    assert_eq!(
        (census.count(IPC_SUBSCRIBERS), census.bytes(IPC_SUBSCRIBERS)),
        (0, 0)
    );
    assert!(served.state_mut().ipc_events.wanted().is_empty());
    assert!(matches!(
        ask(
            &mut event_loop,
            &mut served,
            server.path(),
            &Request::Version
        ),
        Some(Response::Ok(_))
    ));
}

/// m6-plan 4.7's L2: a send buffer so small that the socket takes part of a line (a group's
/// long name), then more events than the queue holds while that line is in mid-send: the
/// client reads whole JSON lines only, `seq` skips at the lag alone (the stream checks it),
/// and a snapshot and the events after follow.
#[test]
fn an_overflow_after_a_partial_write_into_a_small_send_buffer() {
    let mut served = served(Fixture::new().unwrap());
    let census = served.fixture.state().census().clone();
    served.state_mut().ipc_events = Subscriptions::with_limits(
        &census,
        SubscriberLimits {
            queue: QueueLimits {
                queued: 16 << 10,
                ..QueueLimits::default()
            },
            ..SubscriberLimits::default()
        },
    );
    let (server, client) = UnixStream::pair().expect("a socket pair");
    server.set_nonblocking(true).expect("non-blocking");
    rustix::net::sockopt::set_socket_send_buffer_size(&server, 1).expect("a small buffer");
    served
        .state_mut()
        .ipc_events
        .subscribe(
            ConnectionKey::next(),
            &[EventKind::Groups, EventKind::Config],
            &server,
        )
        .expect("subscribed");
    let mut client = StreamClient::new(client);
    iterate(&mut served);
    client.read_all();
    // The socket takes part of the next line only (12 KiB): it is in mid-send when the queue
    // overflows.
    served.state_mut().windows.declare_groups(vec![GroupSpec {
        id: GroupId(1),
        name: "g".repeat(12 << 10),
        head: None,
        cell: Some((0, 0)),
    }]);
    iterate(&mut served);
    let unread = client.unread();
    assert!(
        !unread.is_empty() && !unread.ends_with(b"\n"),
        "a partial write: the socket holds {} bytes",
        unread.len()
    );
    let mut partial = false;
    for round in 0..600 {
        assert!(served.state_mut().reload_config().is_err());
        iterate(&mut served);
        if round % 40 == 0 {
            client.read(29);
            partial |= !client.bytes.ends_with(b"\n");
        }
    }
    assert!(partial, "the client read part of a line");
    for _ in 0..40 {
        client.read_all();
        assert!(served.state_mut().reload_config().is_err());
        iterate(&mut served);
    }
    client.read_all();
    assert!(!client.lags().is_empty(), "it lagged");
    assert!(client.syncs().len() >= 2, "it synced again");
    assert!(matches!(
        client.received.last(),
        Some(Received::Event { .. })
    ));
}

/// Many clients that subscribe and never read: none is cut off, a 17th is refused (and its
/// connection still answers), the census counts them within their queues' caps, and the
/// server goes on answering others.
#[test]
fn many_clients_that_never_read() {
    let dir = runtime_dir();
    let (mut event_loop, server) = serve(dir.path(), getuid()).expect("the server listens");
    let mut served = served(Fixture::new().unwrap());
    let cap = 16 << 10;
    let census = served.fixture.state().census().clone();
    served.state_mut().ipc_events = Subscriptions::with_limits(
        &census,
        SubscriberLimits {
            queue: QueueLimits {
                queued: cap,
                ..QueueLimits::default()
            },
            ..SubscriberLimits::default()
        },
    );
    let mut silent: Vec<UnixStream> = (0..16)
        .map(|_| {
            let mut stream = UnixStream::connect(server.path()).unwrap();
            write(&mut stream, &Request::Subscribe { events: vec![] });
            stream
        })
        .collect();
    pump(
        &mut event_loop,
        &mut served,
        |served| served.fixture.census().count(IPC_SUBSCRIBERS) == 16,
        50,
    );
    let refused = ask(
        &mut event_loop,
        &mut served,
        server.path(),
        &Request::Subscribe { events: vec![] },
    );
    assert!(
        matches!(
            refused,
            Some(Response::Error {
                code: ErrorCode::Refused,
                ..
            })
        ),
        "{refused:?}"
    );
    // More than a socket buffer and a queue of events each.
    for _ in 0..4000 {
        assert!(served.state_mut().reload_config().is_err());
        iterate(&mut served);
    }
    event_loop
        .dispatch(Some(Duration::ZERO), &mut served)
        .expect("the loop runs");
    let census = served.fixture.census();
    assert_eq!(census.count(IPC_SUBSCRIBERS), 16, "none is cut off");
    assert!(
        census.bytes(IPC_SUBSCRIBERS) <= 16 * (cap + 4096) as u64,
        "{} bytes",
        census.bytes(IPC_SUBSCRIBERS)
    );
    assert!(matches!(
        ask(
            &mut event_loop,
            &mut served,
            server.path(),
            &Request::Version
        ),
        Some(Response::Ok(_))
    ));
    // One reads at last: whole lines, then a lag and a snapshot.
    let mut reader = StreamClient::new(silent.remove(0));
    for _ in 0..200 {
        reader.read_all();
        pump(&mut event_loop, &mut served, |_| false, 1);
        if !reader.lags().is_empty() && reader.syncs().len() >= 2 {
            break;
        }
    }
    assert!(!reader.lags().is_empty() && reader.syncs().len() >= 2);
}

fn write(stream: &mut UnixStream, request: &Request) {
    use std::io::Write as _;
    stream
        .write_all(&LineCodec::default().encode(request).unwrap())
        .expect("the request is sent");
}

/// Pumps the loop and ends each round as an iteration does, `rounds` times or until `done`.
fn pump(
    event_loop: &mut calloop::EventLoop<'static, Served>,
    served: &mut Served,
    done: impl Fn(&Served) -> bool,
    rounds: usize,
) {
    for _ in 0..rounds {
        event_loop
            .dispatch(Some(Duration::from_millis(5)), served)
            .expect("the loop runs");
        iterate(served);
        if done(served) {
            return;
        }
    }
}

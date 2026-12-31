// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the app with a policy host the test plays (`FakePolicy`) on a real socket pair: the
//! pre-map wait, the deadlines, the input held for a binding's answer, the cut of a host
//! that does not read, and the switches between the host and FloatingPolicy. The policy's
//! clock is the test's; the loop's work is the test's calls of `policy_readable` and
//! `policy_due`.

use std::sync::Arc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point};
use koke_policy::contract::{
    Answer, BindingAction, BindingDecl, BindingFlags, BindingRefusal, CallbackId, Command,
    DecorationMode, Event, FromPolicy, HoverCause, ManageReply, PolicyWindowId, RefusedBinding,
    Reply, Request, RequestKind, ToPolicy, WindowState, World,
};
use koke_policy::session::PROTOCOL_VERSION;
use koke_time::{ManualClock, MonoTime};

use super::bridge;
use super::remote::{ConnectionId, RemoteLimits};
use crate::app::activation::Outcome;
use crate::testkit::client::{ClientToplevel, SeatEvent, TestClient, TokenSpec};
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{
    KEY_A, KEY_B, KEY_F2, KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTMETA, KEY_LEFTSHIFT, KEY_P, KEY_TAB,
};
use crate::wm::WindowId;

/// xkb's mask of Shift in `wl_keyboard.modifiers`.
const SHIFT_MASK: u32 = 1;

/// The fixture with the policy's clock the test's, and a host connected that said `Hello`
/// and read the welcome.
struct Hosted {
    fixture: Fixture,
    clock: Arc<ManualClock>,
    host: FakePolicy,
    conn: ConnectionId,
    /// The version of the contract the host speaks.
    version: u32,
}

impl Hosted {
    /// A host of the second stage of the contract (the lowest kokeWM speaks: k = 2).
    fn new() -> Self {
        Self::with(Fixture::new().expect("a fixture"), RemoteLimits::default())
    }

    /// A host of the second stage of the contract.
    fn tier2() -> Self {
        Self::speaking(
            Fixture::new().expect("a fixture"),
            RemoteLimits::default(),
            2,
        )
    }

    /// `fixture`, with a host of the second stage whose connection lives by `limits`.
    fn with(fixture: Fixture, limits: RemoteLimits) -> Self {
        Self::speaking(fixture, limits, 2)
    }

    /// `fixture`, with a host of `version` whose connection lives by `limits`.
    fn speaking(fixture: Fixture, limits: RemoteLimits, version: u32) -> Self {
        Self::opened(fixture, limits, version, false)
    }

    /// `fixture`, with a host of the second stage whose connection lives by `limits` and whose
    /// socket holds next to nothing, so that what it does not read waits in kokeWM at once.
    fn with_small_buffers(fixture: Fixture, limits: RemoteLimits) -> Self {
        Self::opened(fixture, limits, 2, true)
    }

    fn opened(fixture: Fixture, limits: RemoteLimits, version: u32, small: bool) -> Self {
        Self::opened_with(fixture, limits, version, small).0
    }

    /// [`Self::speaking`], with what the host was told after the whole world
    /// ([`Self::connect_told`]).
    fn opened_told(fixture: Fixture, limits: RemoteLimits, version: u32) -> (Self, Vec<ToPolicy>) {
        Self::opened_with(fixture, limits, version, false)
    }

    fn opened_with(
        mut fixture: Fixture,
        limits: RemoteLimits,
        version: u32,
        small: bool,
    ) -> (Self, Vec<ToPolicy>) {
        let clock = Arc::new(ManualClock::new(MonoTime::from_since_origin(
            Duration::from_secs(1),
        )));
        let policy = &mut fixture.state_mut().policy;
        policy.use_clock(clock.clone());
        policy.use_remote_limits(limits);
        let (ours, host) = FakePolicy::pair().expect("a socket pair");
        if small {
            host.shrink_buffers(&ours);
        }
        let mut hosted = Self {
            fixture,
            clock,
            host,
            conn: ConnectionId(0),
            version,
        };
        let (_, told) = hosted.connect_told(ours);
        (hosted, told)
    }

    /// Connects a host over `ours`, which says `Hello` and reads the welcome.
    fn connect(&mut self, ours: std::os::unix::net::UnixStream) -> World {
        self.connect_told(ours).0
    }

    /// [`Self::connect`], with what the host was told after the whole world: nothing below
    /// version 5; at version 5 only the window under the pointer, the last as a scene change
    /// (judgment-log 147).
    fn connect_told(&mut self, ours: std::os::unix::net::UnixStream) -> (World, Vec<ToPolicy>) {
        self.conn = self
            .fixture
            .state_mut()
            .connect_policy(ours)
            .expect("connected");
        self.host.hello_in(self.version);
        assert!(self.readable());
        let welcome = self.host.pending();
        let [
            ToPolicy::Welcome {
                protocol_version, ..
            },
            ToPolicy::FullState(world),
            told @ ..,
        ] = welcome.as_slice()
        else {
            panic!("a welcome and the whole world: {welcome:?}");
        };
        assert_eq!(*protocol_version, self.version.min(PROTOCOL_VERSION));
        if *protocol_version < 5 {
            assert!(told.is_empty(), "nothing after the whole world: {told:?}");
        } else {
            assert!(
                told.iter()
                    .all(|msg| matches!(msg, ToPolicy::Event(Event::PointerHover { .. }))),
                "only the window under the pointer after the whole world: {told:?}"
            );
            assert!(
                told.last().is_none_or(|msg| matches!(
                    msg,
                    ToPolicy::Event(Event::PointerHover {
                        cause: HoverCause::Scene,
                        ..
                    })
                )),
                "the last told as a scene change: {told:?}"
            );
        }
        (world.clone(), told.to_vec())
    }

    /// The loop's work when the host's connection is readable.
    fn readable(&mut self) -> bool {
        self.fixture.state_mut().policy_readable(self.conn)
    }

    /// Moves the policy's clock by `ms` and does the loop's work at the deadline.
    fn advance(&mut self, ms: u64) {
        self.clock.advance(Duration::from_millis(ms));
        self.fixture.state_mut().policy_due();
    }

    /// The next request the host was sent (and the worlds and events before it).
    fn request(&mut self) -> Request {
        loop {
            match self.host.recv() {
                Some(ToPolicy::Request(request)) => return request,
                Some(_) => {}
                None => panic!("no request came"),
            }
        }
    }

    /// The host answers `request` with `reply`, and the loop reads it.
    fn answer(&mut self, request: &Request, reply: Reply) {
        self.host.send(FromPolicy::Answer(Answer {
            seq: request.seq,
            reply,
            along: Vec::new(),
        }));
        assert!(self.readable());
    }

    /// The host answers `request` with `reply` and the commands `along` it, and the loop
    /// reads it.
    fn answer_along(&mut self, request: &Request, reply: Reply, along: Vec<Command>) {
        self.host.send(FromPolicy::Answer(Answer {
            seq: request.seq,
            reply,
            along,
        }));
        assert!(self.readable());
    }

    /// The host sends `commands` on its own, and the loop reads them.
    fn send(&mut self, commands: Vec<Command>) {
        self.host.send(FromPolicy::Commands(commands));
        assert!(self.readable());
    }

    /// The numbers of the requests whose answers kokeWM told the host it dropped, of what
    /// it sent and the host did not read.
    fn dropped(&mut self) -> Vec<u64> {
        self.host
            .pending()
            .into_iter()
            .filter_map(|msg| match msg {
                ToPolicy::Event(Event::AnswerDropped { seq }) => Some(seq),
                _ => None,
            })
            .collect()
    }

    /// The host declares `spec` to call back `callback`.
    fn bind(&mut self, spec: &str, callback: u32) {
        self.declare(&[spec], callback);
    }

    /// The host declares each of `specs` to call back `callback`.
    fn declare(&mut self, specs: &[&str], callback: u32) {
        let decls = specs
            .iter()
            .map(|spec| BindingDecl {
                spec: (*spec).into(),
                action: BindingAction::Callback(CallbackId(callback)),
                flags: BindingFlags::default(),
            })
            .collect();
        self.host
            .send(FromPolicy::Commands(vec![Command::SetBindings(decls)]));
        assert!(self.readable());
    }

    /// The declarations kokeWM told the host it refused next.
    fn refused(&mut self) -> Vec<RefusedBinding> {
        loop {
            match self.host.recv() {
                Some(ToPolicy::Event(Event::BindingsRefused(refused))) => return refused,
                Some(_) => {}
                None => panic!("the host was told of no refusal"),
            }
        }
    }

    /// Maps a toplevel of `client` whose placement the host answers in time with (`x`, `y`).
    fn map_placed(&mut self, client: &mut TestClient, x: f64, y: f64) -> ClientToplevel {
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.fixture.roundtrip(client).expect("a roundtrip");
        let request = self.request();
        assert!(matches!(request.kind, RequestKind::Manage { .. }));
        self.answer(&request, placed(x, y));
        self.fixture.roundtrip(client).expect("a roundtrip");
        client.ack_configure_and_attach(toplevel).expect("attached");
        self.fixture.roundtrip(client).expect("a roundtrip");
        toplevel
    }

    /// Where the frame of each mapped window is, by id.
    fn corners(&self) -> Vec<(WindowId, Point<f64, GlobalLogical>)> {
        corners(&self.fixture)
    }

    /// Two clients' windows, `b`'s at (600, 0) and `a`'s at the origin, which has the
    /// keyboard (a click); `b` asks for its window to be activated with a token of `a`'s,
    /// and the host is sent the request.
    fn activation_asked(&mut self) -> Activation {
        let mut a = self.fixture.connect().expect("a client");
        let mut b = self.fixture.connect().expect("a client");
        let wb = self.map_placed(&mut b, 600.0, 0.0);
        let wa = self.map_placed(&mut a, 0.0, 0.0);
        self.fixture.click(20.0, 20.0);
        self.fixture.settle(&mut [&mut a, &mut b]).expect("settled");
        let [ida, idb] = self.fixture.state().windows().world().stack[..] else {
            panic!("two windows");
        };
        assert_eq!(self.fixture.state().window_focus(), Some(ida));

        let token = a
            .request_activation_token(TokenSpec {
                surface: Some(wa.into()),
                serial: true,
            })
            .expect("a token request");
        self.fixture.settle(&mut [&mut a, &mut b]).expect("settled");
        let token = a.activation_token(token).expect("answered").to_owned();
        b.activate(wb, &token).expect("a request");
        self.fixture.settle(&mut [&mut a, &mut b]).expect("settled");

        let request = self.request();
        assert!(
            matches!(request.kind, RequestKind::Activate { .. }),
            "{request:?}"
        );
        Activation {
            a,
            b,
            wb,
            ida,
            idb,
            request,
        }
    }

    /// Lets the clients of `activation` see what follows.
    fn settle(&mut self, activation: &mut Activation) {
        self.fixture
            .settle(&mut [&mut activation.a, &mut activation.b])
            .expect("settled");
    }

    /// What became of the latest request to activate a window.
    fn activation_outcome(&self) -> Option<Outcome> {
        let outcomes = self.fixture.state().activation_outcomes();
        outcomes.last().map(|&(_, outcome)| outcome)
    }
}

/// A request to activate `b`'s window `wb` (`idb`) that the host was sent, while `a`'s
/// window (`ida`) has the keyboard ([`Hosted::activation_asked`]).
struct Activation {
    a: TestClient,
    b: TestClient,
    wb: ClientToplevel,
    ida: WindowId,
    idb: WindowId,
    request: Request,
}

fn corners(fixture: &Fixture) -> Vec<(WindowId, Point<f64, GlobalLogical>)> {
    fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .map(|w| (w.id, w.rect.origin()))
        .collect()
}

fn placed(x: f64, y: f64) -> Reply {
    Reply::Manage(ManageReply {
        x,
        y,
        size: None,
        state: WindowState::Normal,
        focus: true,
        decoration: DecorationMode::Client,
        open: None,
        group: None,
        tiled: koke_policy::contract::TiledEdges::NONE,
    })
}

fn at(x: f64, y: f64) -> Point<f64, GlobalLogical> {
    Point::new(x, y)
}

/// The keys `client` got while the keyboard was on `toplevel`, each with whether Shift was
/// held as the client knew then (the compositor sends a key's modifiers after the key, as
/// Smithay does since upstream 5a7e248: a modifier key comes before its own change).
fn keys_on(client: &TestClient, toplevel: ClientToplevel) -> Vec<(u32, bool, bool)> {
    let mut on = None;
    let mut depressed = 0;
    let mut keys = Vec::new();
    for event in client.seat_events() {
        match *event {
            SeatEvent::KeyboardEnter { surface, .. } => on = surface,
            SeatEvent::KeyboardLeave { .. } => on = None,
            SeatEvent::Modifiers { depressed: mask } => depressed = mask,
            SeatEvent::Key { key, pressed } if on == Some(toplevel) => {
                keys.push((key, pressed, depressed & SHIFT_MASK != 0));
            }
            _ => {}
        }
    }
    keys
}

/// Whether each key `client` got pressed it also got released (or lost with a leave).
fn balanced(client: &TestClient) -> bool {
    let mut held = Vec::new();
    for event in client.seat_events() {
        match event {
            SeatEvent::KeyboardEnter { keys, .. } => held.clone_from(keys),
            SeatEvent::KeyboardLeave { .. } => held.clear(),
            SeatEvent::Key { key, pressed: true } => held.push(*key),
            SeatEvent::Key {
                key,
                pressed: false,
            } => held.retain(|k| k != key),
            _ => {}
        }
    }
    held.is_empty()
}

#[test]
fn the_initial_configure_waits_for_the_hosts_placement() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let request = hosted.request();
    assert!(!client.is_configured(toplevel), "the configure waits");

    hosted.answer(&request, placed(200.0, 100.0));
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_configured(toplevel));
    client.ack_configure_and_attach(toplevel).expect("attached");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        hosted.corners().iter().map(|(_, c)| *c).collect::<Vec<_>>(),
        [at(200.0, 100.0)]
    );
}

/// The host answers after the deadline: the window was placed in its stead by then, and
/// the late answer moves nothing.
#[test]
fn an_answer_after_the_deadline_does_nothing() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let request = hosted.request();

    hosted.advance(99);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!client.is_configured(toplevel), "not before the deadline");
    hosted.advance(1);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_configured(toplevel), "FloatingPolicy's placement");
    client.ack_configure_and_attach(toplevel).expect("attached");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let before = hosted.corners();
    let configures = client.configures(toplevel).len();

    hosted.answer(&request, placed(500.0, 500.0));
    hosted.advance(1000);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(hosted.corners(), before);
    assert_eq!(before[0].1, at(0.0, 0.0), "the top left of the output");
    assert_eq!(client.configures(toplevel).len(), configures);
}

/// While the host decides a binding, the input waits raw: once it moved the focus, the
/// held Shift+a reaches the newly focused window as Shift and a, an "A".
#[test]
fn a_held_shift_a_lands_as_a_capital_at_the_new_focus() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    let first = hosted.map_placed(&mut client, 0.0, 0.0);
    let second = hosted.map_placed(&mut client, 300.0, 0.0);
    let first_id = hosted.corners()[0].0;
    hosted.bind("Mod+B", 7);

    hosted.fixture.key(KEY_LEFTMETA, true);
    hosted.fixture.key(KEY_B, true);
    for (key, pressed) in [
        (KEY_B, false),
        (KEY_LEFTMETA, false),
        (KEY_LEFTSHIFT, true),
        (KEY_A, true),
        (KEY_A, false),
        (KEY_LEFTSHIFT, false),
    ] {
        hosted.fixture.key(key, pressed);
    }
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keys_on(&client, second),
        [(KEY_LEFTMETA, true, false)],
        "the rest waits for the answer"
    );

    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::Binding {
            callback: CallbackId(7),
            // The second stage's binding says where the pointer is.
            pointer: Some(koke_policy::contract::Point { x: 0.0, y: 0.0 })
        }
    );
    hosted.clock.advance(Duration::from_millis(20));
    hosted.answer(
        &request,
        Reply::Commands(vec![Command::Focus {
            id: bridge::policy_window(first_id),
        }]),
    );
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(keys_on(&client, second), [(KEY_LEFTMETA, true, false)]);
    let keys: Vec<_> = keys_on(&client, first)
        .into_iter()
        .filter(|(key, ..)| *key != KEY_LEFTMETA)
        .collect();
    assert_eq!(
        keys,
        [
            (KEY_LEFTSHIFT, true, false),
            (KEY_A, true, true),
            (KEY_A, false, true),
            (KEY_LEFTSHIFT, false, true),
        ],
        "an A at the new focus"
    );
    assert!(balanced(&client));
}

/// The host never answers the binding: at its deadline nothing is done in its stead, and
/// the held input goes on; a host that goes away lets the input go on at once. No release
/// is dropped either way.
#[test]
fn no_release_is_dropped_when_the_host_is_late_or_goes() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    hosted.bind("Mod+B", 7);
    client.take_seat_events();

    let press_and_wait = |hosted: &mut Hosted| {
        hosted.fixture.key(KEY_A, true);
        hosted.fixture.key(KEY_LEFTMETA, true);
        hosted.fixture.key(KEY_B, true);
        for key in [KEY_A, KEY_B, KEY_LEFTMETA] {
            hosted.fixture.key(key, false);
        }
    };
    press_and_wait(&mut hosted);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!balanced(&client), "the releases wait");
    hosted.request();

    hosted.advance(49);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!balanced(&client), "not before the deadline");
    hosted.advance(1);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(balanced(&client), "{:?}", client.seat_events());
    assert_eq!(
        client.keys(),
        [
            (KEY_A, true),
            (KEY_LEFTMETA, true),
            (KEY_A, false),
            (KEY_LEFTMETA, false)
        ]
    );

    client.take_seat_events();
    press_and_wait(&mut hosted);
    hosted.request();
    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable(), "the host went");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(balanced(&client), "{:?}", client.seat_events());
}

/// The world is made for the messages it is sent for alone: not for what else a host says.
#[test]
fn a_world_is_made_only_for_a_host_that_is_sent_it() {
    let mut hosted = Hosted::new();
    let serial = |hosted: &mut Hosted| hosted.fixture.state_mut().policy.serial;
    let before = serial(&mut hosted);
    hosted.host.send(FromPolicy::Pong { nonce: 0 });
    assert!(hosted.readable());
    assert_eq!(serial(&mut hosted), before, "no world for a pong");

    hosted.host.send(FromPolicy::Resync);
    assert!(hosted.readable());
    let sent = hosted.host.pending();
    let [ToPolicy::FullState(world)] = sent.as_slice() else {
        panic!("the whole world: {sent:?}");
    };
    assert_eq!(world.serial, before + 1);
}

/// A host that does not read what it is sent is cut once too much waits for it; until
/// another one says `Hello`, FloatingPolicy places new windows at once.
#[test]
fn a_slow_reader_is_cut() {
    let limits = RemoteLimits {
        unread: 16 * 1024,
        ..RemoteLimits::default()
    };
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let window = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let mut hosted = Hosted::with_small_buffers(fixture, limits);

    // Each Shift is an event the host is sent, after what changed of the world since (the
    // second stage's): the window with its new title.
    let mut events = 0;
    while hosted.readable() {
        assert!(events < 10_000, "never cut");
        events += 1;
        let title = format!("{events:05}{}", "t".repeat(1000));
        client.set_title(window, &title).expect("a title");
        client.commit(window).expect("a commit");
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        hosted.fixture.key(KEY_LEFTSHIFT, true);
        hosted.fixture.key(KEY_LEFTSHIFT, false);
    }
    assert!(hosted.host.is_closed());

    let toplevel = client.create_toplevel().expect("a toplevel");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_configured(toplevel), "placed at once");
}

/// The host goes and another connects: it gets the whole world as it is, with the windows,
/// their stack and the focus.
#[test]
fn a_reconnect_sends_the_full_state() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 10.0, 10.0);
    hosted.map_placed(&mut client, 400.0, 10.0);
    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());

    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    let world = hosted.connect(ours);

    let ids: Vec<PolicyWindowId> = hosted
        .corners()
        .iter()
        .map(|(id, _)| bridge::policy_window(*id))
        .collect();
    assert_eq!(
        world
            .windows
            .iter()
            .map(|w| (w.id, w.rect.x, w.rect.y))
            .collect::<Vec<_>>(),
        [(ids[0], 10.0, 10.0), (ids[1], 400.0, 10.0)]
    );
    assert_eq!(world.stack, [ids[1], ids[0]]);
    assert_eq!(world.window_focus, Some(ids[1]));
}

/// The host goes and comes back: FloatingPolicy takes over without moving a window, and
/// hands back without moving one either; meanwhile it places new windows at once.
#[test]
fn switching_policies_does_not_move_windows() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    let placed_first = hosted.map_placed(&mut client, 300.0, 200.0);
    let size = client.last_configure(placed_first).map(|c| c.size);

    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    hosted.advance(1000);
    let first = hosted.corners();
    assert_eq!(first[0].1, at(300.0, 200.0));

    let second = client.create_toplevel().expect("a toplevel");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_configured(second), "placed at once");
    client.ack_configure_and_attach(second).expect("attached");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    let both = hosted.corners();
    assert_eq!(both[0], first[0]);

    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    hosted.connect(ours);
    hosted.advance(1000);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(hosted.corners(), both);
    assert_eq!(
        client.last_configure(placed_first).map(|c| c.size),
        size,
        "no new size either"
    );
}

/// Mod+Ctrl+Shift+P hands the policy over to FloatingPolicy: the host is asked nothing,
/// and new windows are placed at once; pressed again, it hands the policy back.
#[test]
fn the_emergency_combination_hands_the_policy_over_and_back() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    let toggle = [KEY_LEFTMETA, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_P];

    hosted.fixture.key_combo(&toggle);
    let first = client.create_toplevel().expect("a toplevel");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_configured(first), "placed at once");
    assert!(
        !hosted
            .host
            .pending()
            .iter()
            .any(|msg| matches!(msg, ToPolicy::Request(_))),
        "the host is asked nothing"
    );

    hosted.fixture.key_combo(&toggle);
    let second = client.create_toplevel().expect("a toplevel");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!client.is_configured(second), "the host is asked again");
    assert!(matches!(hosted.request().kind, RequestKind::Manage { .. }));
}

/// CP-M2-1 F2 with W2's addressees: the host's key calls back 1, as FloatingPolicy's
/// Alt+Tab does. Nothing is done in the stead of a host that answers late (FloatingPolicy
/// does not read the host's callbacks, so the windows do not cycle), and its late answer
/// does nothing either.
#[test]
fn a_late_answer_to_the_hosts_callback_1_does_not_cycle_the_windows() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    hosted.map_placed(&mut client, 300.0, 300.0);
    hosted.bind("Mod+B", 1);
    let windows = |hosted: &Hosted| {
        let state = hosted.fixture.state();
        (state.window_focus(), state.windows().world().stack)
    };
    let before = windows(&hosted);
    let [front, back] = before.1[..] else {
        panic!("two windows: {before:?}");
    };
    assert_eq!(before.0, Some(front));

    hosted.fixture.key_combo(&[KEY_LEFTMETA, KEY_B]);
    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::Binding {
            callback: CallbackId(1),
            // The second stage's binding says where the pointer is.
            pointer: Some(koke_policy::contract::Point { x: 0.0, y: 0.0 })
        }
    );
    hosted.advance(50);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(windows(&hosted), before, "nothing in the host's stead");

    let back = bridge::policy_window(back);
    hosted.answer(
        &request,
        Reply::Commands(vec![
            Command::Raise { id: back },
            Command::Focus { id: back },
        ]),
    );
    hosted.advance(1);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(windows(&hosted), before, "the late answer does nothing");
}

/// D6 through W2's port: an activation is the host's to decide (`Activate`, within its
/// 100 ms); for a host that does not answer in time FloatingPolicy decides in its stead,
/// which lets the token of the client that held the keyboard activate the window.
#[test]
fn an_activation_the_host_does_not_answer_is_decided_by_floating_policy() {
    let mut hosted = Hosted::new();
    let mut asked = hosted.activation_asked();

    hosted.advance(99);
    assert_eq!(
        hosted.fixture.state().window_focus(),
        Some(asked.ida),
        "not before the deadline"
    );
    hosted.advance(1);
    hosted.settle(&mut asked);
    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.idb));
    assert!(asked.b.is_activated(asked.wb));
}

/// B9-02: the host answers an activation in time but with a reply of another kind (no
/// verdict): that is as no answer, and FloatingPolicy's, which lets the token of the client
/// that held the keyboard activate the window, applies at once.
#[test]
fn an_activation_answered_with_another_kind_is_decided_by_floating_policy() {
    let mut hosted = Hosted::new();
    let mut asked = hosted.activation_asked();

    hosted.answer(&asked.request, Reply::Commands(Vec::new()));
    hosted.settle(&mut asked);

    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.idb));
    assert!(asked.b.is_activated(asked.wb));
}

/// B6-03, ADR-018 (kokeWM's typing rule wins over the policy's answer): the user starts
/// typing into the focused window while the host decides an activation; the host's Allow
/// that comes then does not take the keyboard from that window.
#[test]
fn typing_that_starts_while_the_host_decides_an_activation_holds_it_off() {
    let mut hosted = Hosted::new();
    let mut asked = hosted.activation_asked();
    hosted.fixture.key(KEY_A, true);
    hosted.fixture.key(KEY_A, false);
    hosted.settle(&mut asked);

    hosted.answer(&asked.request, Reply::Allow(true));
    hosted.settle(&mut asked);

    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.ida));
    assert_eq!(hosted.fixture.state().windows().world().stack[0], asked.ida);
    assert!(!asked.b.is_activated(asked.wb));
    assert_eq!(hosted.activation_outcome(), Some(Outcome::Typing));
}

/// B6-03: the session locks while the host decides an activation; the host's Allow waits
/// for the unlock, as a request made while the session is locked does, and applies then
/// without asking the host again.
#[test]
fn an_activation_the_host_allows_during_a_lock_applies_after_the_unlock() {
    let mut hosted = Hosted::new();
    let mut asked = hosted.activation_asked();
    hosted.fixture.state_mut().activation_lock_changed(true);

    hosted.answer(&asked.request, Reply::Allow(true));
    hosted.settle(&mut asked);
    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.ida));
    assert_eq!(hosted.activation_outcome(), Some(Outcome::UntilUnlocked));

    hosted.fixture.state_mut().activation_lock_changed(false);
    hosted.settle(&mut asked);
    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.idb));
    assert!(asked.b.is_activated(asked.wb));
    let activated = hosted
        .fixture
        .state()
        .activation_outcomes()
        .iter()
        .filter(|&&(_, outcome)| outcome == Outcome::Activated)
        .count();
    assert_eq!(activated, 1);
    assert!(
        !hosted
            .host
            .pending()
            .iter()
            .any(|msg| matches!(msg, ToPolicy::Request(_))),
        "the host is not asked again"
    );
}

/// B6-03: the window unmaps while the host decides its activation; the host's Allow
/// activates nothing then (it waits for the window to map again).
#[test]
fn an_activation_the_host_allows_after_its_window_unmapped_waits_for_the_map() {
    let mut hosted = Hosted::new();
    let mut asked = hosted.activation_asked();
    asked.b.unmap(asked.wb).expect("unmapped");
    hosted.settle(&mut asked);

    hosted.answer(&asked.request, Reply::Allow(true));
    hosted.settle(&mut asked);

    assert_eq!(hosted.fixture.state().window_focus(), Some(asked.ida));
    assert_eq!(hosted.activation_outcome(), Some(Outcome::UntilMapped));
}

/// B9-01, ADR-018 (the commands a host decides along with an answer are its own): the host
/// hid `b`'s window (its workspace is not shown), and FloatingPolicy's Allow activated it at
/// the deadline. The host's late answer comes after the commands it decided along with it
/// (the C# SDK's switch to that workspace): the answer is dropped, and the commands apply
/// all the same, so they hide `a`'s window too.
#[test]
fn commands_sent_ahead_of_a_late_answer_still_apply() {
    let mut hosted = Hosted::new();
    let mut a = hosted.fixture.connect().expect("a client");
    let mut b = hosted.fixture.connect().expect("a client");
    let wb = hosted.map_placed(&mut b, 600.0, 0.0);
    let wa = hosted.map_placed(&mut a, 0.0, 0.0);
    hosted.fixture.click(20.0, 20.0);
    hosted
        .fixture
        .settle(&mut [&mut a, &mut b])
        .expect("settled");
    let [ida, idb] = hosted.fixture.state().windows().world().stack[..] else {
        panic!("two windows");
    };
    let (pa, pb) = (bridge::policy_window(ida), bridge::policy_window(idb));
    let hidden = |hosted: &Hosted, id: WindowId| {
        let world = hosted.fixture.state().windows().world();
        world.windows.iter().any(|w| w.id == id && w.hidden)
    };
    hosted
        .host
        .send(FromPolicy::Commands(vec![Command::SetVisible {
            id: pb,
            visible: false,
        }]));
    assert!(hosted.readable());
    assert!(hidden(&hosted, idb), "the host hid it");

    let token = a
        .request_activation_token(TokenSpec {
            surface: Some(wa.into()),
            serial: true,
        })
        .expect("a token request");
    hosted
        .fixture
        .settle(&mut [&mut a, &mut b])
        .expect("settled");
    let token = a.activation_token(token).expect("answered").to_owned();
    b.activate(wb, &token).expect("a request");
    hosted
        .fixture
        .settle(&mut [&mut a, &mut b])
        .expect("settled");
    let request = hosted.request();
    assert!(
        matches!(request.kind, RequestKind::Activate { .. }),
        "{request:?}"
    );
    hosted.advance(100);
    hosted
        .fixture
        .settle(&mut [&mut a, &mut b])
        .expect("settled");
    assert!(!hidden(&hosted, idb), "FloatingPolicy's Allow shows it");
    assert!(!hidden(&hosted, ida));
    assert_eq!(hosted.fixture.state().window_focus(), Some(idb));
    assert!(b.is_activated(wb));

    hosted.advance(1);
    hosted.host.send(FromPolicy::Commands(vec![
        Command::SetVisible {
            id: pa,
            visible: false,
        },
        Command::SetVisible {
            id: pb,
            visible: true,
        },
        Command::Raise { id: pb },
        Command::Focus { id: pb },
    ]));
    hosted.answer(&request, Reply::Allow(true));
    hosted
        .fixture
        .settle(&mut [&mut a, &mut b])
        .expect("settled");

    assert!(
        hidden(&hosted, ida),
        "the commands ahead of the late answer apply"
    );
    assert!(!hidden(&hosted, idb));
    assert_eq!(hosted.fixture.state().window_focus(), Some(idb));
    assert_eq!(
        hosted.fixture.state().activation_outcomes(),
        [(idb, Outcome::Activated)],
        "one activation: FloatingPolicy's"
    );
}

/// The host is told which of its declarations kokeWM refused, and why; the others are bound.
/// When it binds them all, it is told that too.
#[test]
fn the_host_is_told_the_declarations_it_was_refused() {
    let mut hosted = Hosted::new();
    hosted.declare(
        &[
            "Mod+W",
            "Ctrl+Alt+F1",
            "Mod+Return",
            "Super+W",
            "Mod+Nope",
            "Zenkaku_Hankaku",
        ],
        7,
    );

    let refused = hosted.refused();
    assert_eq!(
        refused
            .iter()
            .map(|r| (r.spec.as_str(), r.reason))
            .collect::<Vec<_>>(),
        [
            ("Ctrl+Alt+F1", BindingRefusal::Emergency),
            ("Mod+Return", BindingRefusal::Configured),
            ("Super+W", BindingRefusal::Duplicate),
            ("Mod+Nope", BindingRefusal::Unreadable),
            ("Zenkaku_Hankaku", BindingRefusal::InputMethodKey),
        ]
    );
    assert!(refused.iter().all(|r| !r.detail.is_empty()));

    hosted.bind("Mod+B", 7);
    assert_eq!(hosted.refused(), []);
}

/// The configuration's bindings change under the host's: kokeWM reads its declarations
/// again and tells it what it refuses now.
#[test]
fn the_host_is_told_again_when_the_configuration_takes_its_keys() {
    let mut hosted = Hosted::new();
    hosted.declare(&["Mod+B", "Mod+W"], 7);
    assert_eq!(hosted.refused(), []);

    let state = hosted.fixture.state_mut();
    let mut base = state.config_bindings().table.clone();
    base.declare(
        crate::input::binding::Tier::Config,
        "Mod+W",
        crate::input::binding::BindingFlags::default(),
        crate::input::binding::Action::Exit,
    )
    .expect("Mod+W is free in the configuration");
    state.set_binding_base(base);

    let refused = hosted.refused();
    assert_eq!(
        refused
            .iter()
            .map(|r| (r.spec.as_str(), r.reason))
            .collect::<Vec<_>>(),
        [("Mod+W", BindingRefusal::Configured)]
    );
}

/// A window's tag stays with kokeWM: a host that starts after the one that tagged it finds
/// it in the world it is welcomed with.
#[test]
fn a_tag_outlives_the_host_that_set_it() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 10.0, 10.0);
    let id = bridge::policy_window(hosted.corners()[0].0);
    hosted.host.send(FromPolicy::Commands(vec![Command::SetTag {
        id,
        tag: "ws=2,1".into(),
    }]));
    assert!(hosted.readable());

    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    let world = hosted.connect(ours);

    assert_eq!(
        world
            .windows
            .iter()
            .map(|w| (w.id, w.tag.as_str()))
            .collect::<Vec<_>>(),
        [(id, "ws=2,1")]
    );
}

/// m2-plan 3.5, 3.12 and 7.6 (s6-policy: every window within reach when the host goes while
/// another workspace is shown): the host bound FloatingPolicy's Alt+Shift+Tab (its callback
/// 2) and a key of its own, and hid a window. Once the host is gone FloatingPolicy decides,
/// and the host's keys do what FloatingPolicy binds them to: Alt+Shift+Tab is its cycle,
/// which reaches the hidden window and shows it. The key only the host bound does nothing
/// meanwhile, and the client does not get it either.
#[test]
fn while_the_host_is_away_its_keys_do_what_floating_policy_binds_them_to() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    hosted.map_placed(&mut client, 300.0, 300.0);
    let back = hosted.corners()[0].0;
    let decl = |spec: &str, callback| BindingDecl {
        spec: spec.into(),
        action: BindingAction::Callback(CallbackId(callback)),
        flags: BindingFlags::default(),
    };
    hosted.host.send(FromPolicy::Commands(vec![
        Command::SetBindings(vec![decl("Alt+Shift+Tab", 2), decl("Mod+B", 9)]),
        Command::SetVisible {
            id: bridge::policy_window(back),
            visible: false,
        },
    ]));
    assert!(hosted.readable());
    let hidden = |hosted: &Hosted| {
        let world = hosted.fixture.state().windows().world();
        world
            .windows
            .iter()
            .find(|w| w.id == back)
            .map(|w| w.hidden)
    };
    assert_eq!(hidden(&hosted), Some(true), "the host hid it");

    drop(std::mem::replace(
        &mut hosted.host,
        FakePolicy::pair().expect("a socket pair").1,
    ));
    assert!(!hosted.readable());
    hosted.fixture.key_combo(&[KEY_LEFTMETA, KEY_B]);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        hidden(&hosted),
        Some(true),
        "the host's own key does nothing"
    );
    hosted
        .fixture
        .key_combo(&[KEY_LEFTALT, KEY_LEFTSHIFT, KEY_TAB]);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(hidden(&hosted), Some(false), "the cycle shows it");
    assert_eq!(hosted.fixture.state().window_focus(), Some(back));
    let keys: Vec<u32> = client.keys().iter().map(|&(key, _)| key).collect();
    assert!(
        !keys.contains(&KEY_B) && !keys.contains(&KEY_TAB),
        "the bound keys reach no client: {keys:?}"
    );
}

/// The new-window rule (D6 note, WF's focus-steal-prevent) with the host deciding: it
/// answers a new window with `focus: true` while the user types into the focused window, and
/// the new window maps right behind that window without the keyboard; the host sees so in
/// the world that comes with the window's `WindowMapped`. Once the user was quiet for a
/// second, the host's focus holds again.
#[test]
fn a_new_window_the_host_focuses_waits_behind_while_the_user_types() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    let [typed_into] = hosted.fixture.state().windows().world().stack[..] else {
        panic!("one window");
    };
    hosted.fixture.key(KEY_A, true);
    hosted.fixture.key(KEY_A, false);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    hosted.map_placed(&mut client, 300.0, 300.0);

    assert_eq!(
        hosted.fixture.state().window_focus(),
        Some(typed_into),
        "the keyboard stays"
    );
    let stack = hosted.fixture.state().windows().world().stack;
    let [front, new] = stack[..] else {
        panic!("two windows: {stack:?}");
    };
    assert_eq!(front, typed_into, "right behind the focused window");
    // The second stage's world before the event: the whole one, then what changed.
    let (mut told_stack, mut told_focus) = (None, None);
    let mapped = loop {
        match hosted.host.recv() {
            Some(ToPolicy::FullState(w)) => {
                told_stack = Some(w.stack);
                told_focus = Some(w.window_focus);
            }
            Some(ToPolicy::WorldDelta(delta)) => {
                told_stack = delta.stack.or(told_stack);
                told_focus = delta.window_focus.or(told_focus);
            }
            Some(ToPolicy::Event(Event::WindowMapped(info))) => break info,
            Some(_) => {}
            None => panic!("the host was told of no new window"),
        }
    };
    assert_eq!(mapped.id, bridge::policy_window(new));
    assert_eq!(
        told_stack.expect("the world before the event"),
        [
            bridge::policy_window(typed_into),
            bridge::policy_window(new)
        ]
    );
    if let Some(focus) = told_focus {
        assert_eq!(
            focus,
            Some(bridge::policy_window(typed_into)),
            "the focus told"
        );
    }

    hosted
        .fixture
        .state_mut()
        .age_activation(crate::app::activation::TYPING_QUIET);
    hosted.map_placed(&mut client, 600.0, 0.0);
    let stack = hosted.fixture.state().windows().world().stack;
    assert_eq!(stack.len(), 3, "{stack:?}");
    assert_eq!(
        hosted.fixture.state().window_focus(),
        Some(stack[0]),
        "the quiet user's new window takes the keyboard"
    );
}

/// CP-M2-1 N2 through W2's port: while the host decides a binding (its Mod+B), the input
/// waits raw; Ctrl and Alt pressed meanwhile count for the emergency combinations, so
/// Ctrl+Alt+F2 switches the VT at once, before the answer, and F2 never reaches the client;
/// the held keys reach it in order once the host answered.
#[test]
fn an_emergency_combination_works_while_the_host_decides_a_binding() {
    let mut hosted = Hosted::new();
    let mut client = hosted.fixture.connect().expect("a client");
    hosted.map_placed(&mut client, 0.0, 0.0);
    hosted.bind("Mod+B", 7);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();

    hosted.fixture.key_combo(&[KEY_LEFTMETA, KEY_B]);
    hosted.fixture.key(KEY_LEFTCTRL, true);
    hosted.fixture.key(KEY_LEFTALT, true);
    hosted.fixture.key(KEY_F2, true);
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        hosted.fixture.backend().vt_switches,
        [2],
        "at once, before the answer"
    );
    assert_eq!(client.keys(), [(KEY_LEFTMETA, true)], "the rest waits");

    hosted.fixture.key(KEY_F2, false);
    hosted.fixture.key(KEY_LEFTALT, false);
    hosted.fixture.key(KEY_LEFTCTRL, false);
    let request = hosted.request();
    assert_eq!(
        request.kind,
        RequestKind::Binding {
            callback: CallbackId(7),
            // The second stage's binding says where the pointer is.
            pointer: Some(koke_policy::contract::Point { x: 0.0, y: 0.0 })
        }
    );
    hosted.answer(&request, Reply::Commands(Vec::new()));
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.keys(),
        [
            (KEY_LEFTMETA, true),
            (KEY_LEFTMETA, false),
            (KEY_LEFTCTRL, true),
            (KEY_LEFTALT, true),
            (KEY_LEFTALT, false),
            (KEY_LEFTCTRL, false),
        ],
        "neither B nor F2 reaches the client"
    );
    assert_eq!(hosted.fixture.backend().vt_switches, [2], "once");
}

// kokectl's toplevel and workspace commands through the decision points (m6-plan I4).
mod kokectl;
// kokectl's requests that move, resize, send and change windows, and its exit (ADR-020).
mod kokectl_windows;
mod session_restore;
// The policy's cursors through the contract (m6-plan 4.8, J-4653).
mod cursors;
mod tier2;
mod tier3;
mod tier4;
// The declared copy while a host before the fourth stage speaks (J-7744).
mod tier4_copy_earlier_host;
// The declared copy's second of batching across two batches (J-6365 (a)).
mod tier4_copy_window;
// A declared effect's start when its user shader cannot draw (A11).
mod tier4_effect_starts;
// The tier-4 compatibility matrix: the state starts by the connection kinds (F).
mod tier4_matrix;
// The declared overview modes drawn end to end (O2 and O3 joined).
mod tier4_overview_drawn;
// The declared overview modes open, take input and close (O3).
mod tier4_overview_open;
// A mode of windows closing after its motion gives the keys back first (judgment-log 142).
mod tier4_overview_closing_keys;
// A mode of windows keeps its items' order from its choice or cancel (judgment-log 142).
mod tier4_overview_closing_order;
mod tier4_overviews;
// The shaders the effects under way and the reloaded effects draw with (CXR2-1, CXR2-2).
mod tier4_shader_runs;
// The copy's shaders stay bounded across a long hot reload (CXM1-1).
mod tier4_shader_copy_bounds;
mod tier4_shader_trials;
// UI declarations sent while handed over pass the same fill check (CXR2-3).
mod tier4_held_fills;
// The shader states with the checking child stopped by hand (CP-M7-5).
mod tier4_shader_stopped;
mod tier4_shaders;
mod tier4_simulations;
// The parts of the fifth stage: taken, told, or refused by version (M8's step K).
mod tier5;
// A live cursor through the contract (M8's W-C).
mod tier5_cursors;
// The tier-5 compatibility matrix: the state starts by the connection kinds (M8's F).
mod tier5_matrix;
// An open expo's sends of windows into other workspaces (M8's W-O).
mod tier5_overview_send;
// The window under the pointer told after a welcome and a hand-back (judgment-log 147).
mod tier5_hover;
// What a host of the fifth stage is told of a client's token: from a press (judgment-log 148).
mod tier5_activation;
// A new window's and a window's tiled edges, taken from the sixth stage alone.
mod tier6_tiled;
// What clients say of their toplevels, and the bell, from the seventh stage alone.
mod tier7;
// The user's messages and the overlays, from the eighth stage alone.
mod tier8;
// What is refused of one batch, however much, reaches the host.
mod refused;
mod virtual_outputs;
mod workspace;
// The homes end to end with the C# default host (m7 dog2, J-8150).
mod homes_csharp;
// A restart the user asks for end to end with the C# launcher, under a window a rule hides.
mod restarted_csharp;

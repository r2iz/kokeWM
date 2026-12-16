// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan 4.4, 4.4a; ADR-030 decisions 2, 5, 19, 23; 付録 C の C-07 and C-36): the wire of
//! wlr-output-management against a fake handler, through the test client bound at each
//! version: what a bind is told, the events each version has, the errors of 4.4's table, the
//! objects' lifetimes of 4.4a's (inert heads and modes, released ones, a stopped manager, a
//! configuration destroyed before its answer), what the handler is handed of an `apply` or
//! a `test`, and the census back at 0 when the client goes.

use std::os::unix::net::UnixStream;
use std::sync::Arc;

use koke_resource::census::{Census, CensusKey};
use smithay::reexports::wayland_protocols_wlr::output_management::v1::server::{
    zwlr_output_configuration_head_v1 as configuration_head,
    zwlr_output_configuration_v1 as configuration, zwlr_output_head_v1 as head,
    zwlr_output_manager_v1 as manager, zwlr_output_mode_v1 as mode,
};
use smithay::reexports::wayland_server::Display;
use smithay::reexports::wayland_server::backend::ClientData;
use smithay::reexports::wayland_server::protocol::wl_output::Transform;
use wayland_client::backend::WaylandError;

use super::{
    Answer, AskKind, AskedHead, AskedMode, AskedSettings, ConfigurationAsk, HeadFacts, HeadKey,
    HeadRef, ModeFacts, ObjectKeys, OutputManagement, OutputManagementHandler, VERSION,
    create_global,
};
use crate::protocols::protocol_xml::Element::{Entry, Enum, Event, Request};
use crate::protocols::protocol_xml::Gate::Since;
use crate::protocols::protocol_xml::{GateRow, OUTPUT_MANAGEMENT, ProtocolXml};
use crate::testkit::client::{
    ClientConfiguration, ClientError, ClientHead, ClientMode, ClientOutputManager,
    OutputManagementEvent as E, TestClient,
};

const HEADS: CensusKey = CensusKey::new("test.output_heads");
const MODES: CensusKey = CensusKey::new("test.output_modes");
const CONFIGURATIONS: CensusKey = CensusKey::new("test.output_configurations");

const DP2: HeadKey = HeadKey(521);
const HDMI: HeadKey = HeadKey(548);

const DP2_60: ModeFacts = ModeFacts {
    width: 600,
    height: 360,
    refresh_mhz: 60_000,
    preferred: true,
};
const DP2_30: ModeFacts = ModeFacts {
    width: 600,
    height: 360,
    refresh_mhz: 30_000,
    preferred: false,
};
const HDMI_60: ModeFacts = ModeFacts {
    width: 320,
    height: 240,
    refresh_mhz: 0,
    preferred: true,
};

/// The handler: it records what it is handed, and answers it at once when told how.
struct Fake {
    management: OutputManagement,
    asks: Vec<ConfigurationAsk>,
    /// Answers each ask so, at once.
    answer: Option<Answer>,
}

impl OutputManagementHandler for Fake {
    fn output_management(&mut self) -> &mut OutputManagement {
        &mut self.management
    }

    fn configuration_asked(&mut self, ask: ConfigurationAsk) {
        if let Some(answer) = self.answer {
            let answer = if ask.used {
                Answer::AlreadyUsed
            } else {
                answer
            };
            self.management.answer(ask.configuration, answer);
        }
        self.asks.push(ask);
    }
}

smithay::delegate_dispatch2!(Fake);

struct NoData;
impl ClientData for NoData {}

/// The display with the global, its fake handler and census.
struct Harness {
    display: Display<Fake>,
    fake: Fake,
    census: Census,
}

impl Harness {
    /// DP-2 enabled in 600x360 at 60 Hz (its preferred mode; 30 Hz too) at (0, 0), normal,
    /// scale 1.5, without adaptive sync; HDMI-A-2 disabled, its one mode of no fixed refresh;
    /// at serial 7.
    fn new() -> Self {
        let display = Display::<Fake>::new().expect("a display");
        let handle = display.handle();
        create_global::<Fake>(&handle, |_| true);
        let census = Census::default();
        let keys = ObjectKeys {
            heads: HEADS,
            modes: MODES,
            configurations: CONFIGURATIONS,
        };
        let mut h = Self {
            display,
            fake: Fake {
                management: OutputManagement::new(&handle, &census, keys),
                asks: Vec::new(),
                answer: None,
            },
            census,
        };
        h.tell(|m| {
            m.add_head::<Fake>(DP2, facts("DP-2", "IOC", "27M2V", "0001"));
            m.add_mode::<Fake>(DP2, DP2_60);
            m.add_mode::<Fake>(DP2, DP2_30);
            m.set_enabled(DP2, true);
            m.set_current_mode(DP2, DP2_60);
            m.set_position(DP2, 0, 0);
            m.set_transform(DP2, Transform::Normal);
            m.set_scale(DP2, 1.5);
            m.add_head::<Fake>(HDMI, facts("HDMI-A-2", "", "", ""));
            m.add_mode::<Fake>(HDMI, HDMI_60);
            m.done(7);
        });
        h
    }

    /// The app tells the protocol something, and it is flushed.
    fn tell(&mut self, f: impl FnOnce(&mut OutputManagement)) {
        f(&mut self.fake.management);
        let _ = self.display.flush_clients();
    }

    /// A client, its globals announced.
    fn connect(&mut self) -> TestClient {
        let (server, client) = UnixStream::pair().expect("a socket pair");
        self.display
            .handle()
            .insert_client(server, Arc::new(NoData))
            .expect("the client is accepted");
        let mut client = TestClient::new(client).expect("a client");
        self.roundtrip(&mut client).expect("the globals");
        client
    }

    /// A client that bound the manager at `version`, told the heads.
    fn bound(&mut self, version: u32) -> (TestClient, ClientOutputManager) {
        let mut client = self.connect();
        let manager = client.bind_output_manager(version).expect("the manager");
        self.roundtrip(&mut client).expect("the heads");
        (client, manager)
    }

    /// Pumps until the display answered the client's sync, or ended the client.
    fn roundtrip(&mut self, client: &mut TestClient) -> Result<(), ClientError> {
        let token = client.sync();
        for _ in 0..100 {
            client.flush()?;
            self.display
                .dispatch_clients(&mut self.fake)
                .expect("the display dispatches");
            self.display.flush_clients().expect("the display flushes");
            client.read_and_dispatch()?;
            if client.is_synced(token) {
                return Ok(());
            }
        }
        panic!("the display did not answer");
    }

    fn count(&self, key: CensusKey) -> u64 {
        self.census.snapshot().count(key)
    }
}

fn facts(name: &str, make: &str, model: &str, serial: &str) -> HeadFacts {
    HeadFacts {
        name: name.into(),
        description: format!("{make} - {model} - {name}"),
        physical_size: if make.is_empty() { (0, 0) } else { (600, 340) },
        make: make.into(),
        model: model.into(),
        serial_number: serial.into(),
    }
}

/// The interface and code of the protocol error `result` ended the client with.
fn error_of(result: Result<(), ClientError>) -> (String, u32) {
    match result {
        Err(ClientError::Wayland(WaylandError::Protocol(e))) => (e.object_interface, e.code),
        other => panic!("not a protocol error: {other:?}"),
    }
}

const CONFIGURATION: &str = "zwlr_output_configuration_v1";
const CONFIGURATION_HEAD: &str = "zwlr_output_configuration_head_v1";

/// The head objects `manager` was told, DP-2's and HDMI-A-2's.
fn two_heads(client: &TestClient, manager: ClientOutputManager) -> (ClientHead, ClientHead) {
    let told = client.told_heads(manager);
    let of = |name: &str| {
        told.iter()
            .find(|h| h.name == name)
            .and_then(|h| h.head)
            .expect("the head")
    };
    (of("DP-2"), of("HDMI-A-2"))
}

/// The mode objects of `head` as `manager` told them.
fn modes_of(
    client: &TestClient,
    manager: ClientOutputManager,
    head: ClientHead,
) -> Vec<ClientMode> {
    client
        .told_heads(manager)
        .into_iter()
        .find(|h| h.head == Some(head))
        .map(|h| h.modes)
        .unwrap_or_default()
}

/// A configuration at `serial` that enables DP-2 and disables HDMI-A-2, then `asks`
/// something of DP-2's configuration head.
fn configured(
    h: &mut Harness,
    client: &mut TestClient,
    manager: ClientOutputManager,
    serial: u32,
) -> (
    ClientConfiguration,
    crate::testkit::client::ClientConfigurationHead,
) {
    let (dp2, hdmi) = two_heads(client, manager);
    let configuration = client.create_output_configuration(manager, serial);
    let head = client.enable_output_head(configuration, dp2);
    client.disable_output_head(configuration, hdmi);
    h.roundtrip(client).expect("configured");
    (configuration, head)
}

/// 4.4 "bind": each head and its fixed events, its modes (size, refresh when fixed,
/// preferred), whether it is enabled and, if so, its current mode, position, transform and
/// scale, from v4 its adaptive sync; then `done` at the serial.
#[test]
fn lifetime_output_manager_bind_tells_every_head_then_done() {
    let mut h = Harness::new();
    let (client, manager) = h.bound(4);

    let told = client.told_heads(manager);
    assert_eq!(client.output_serial(manager), Some(7));
    assert_eq!(told.len(), 2);
    let dp2 = &told[0];
    assert_eq!(dp2.name, "DP-2");
    assert_eq!(dp2.description, "IOC - 27M2V - DP-2");
    assert_eq!(dp2.physical_size, Some((600, 340)));
    assert_eq!(dp2.make.as_deref(), Some("IOC"));
    assert_eq!(dp2.serial_number.as_deref(), Some("0001"));
    assert!(dp2.enabled);
    assert_eq!(dp2.modes.len(), 2);
    assert_eq!(dp2.current_mode, Some(dp2.modes[0]));
    let m60 = client.told_mode(dp2.modes[0]);
    assert_eq!(
        (m60.width, m60.height, m60.refresh_mhz, m60.preferred),
        (600, 360, Some(60_000), true)
    );
    assert!(!client.told_mode(dp2.modes[1]).preferred);
    assert_eq!(dp2.position, Some((0, 0)));
    assert_eq!(dp2.transform, Some(0));
    assert_eq!(dp2.scale, Some(1.5));
    assert_eq!(dp2.adaptive_sync, Some(false));
    let hdmi = &told[1];
    assert!(!hdmi.enabled);
    assert_eq!(hdmi.physical_size, None, "an unknown size is not told");
    assert_eq!(hdmi.make, None, "an empty make is not told");
    assert_eq!(
        (hdmi.current_mode, hdmi.position, hdmi.scale),
        (None, None, None)
    );
    assert_eq!(
        client.told_mode(hdmi.modes[0]).refresh_mhz,
        None,
        "no fixed refresh"
    );
    // Nothing comes after the done.
    assert!(matches!(
        client.output_management_events().last(),
        Some(E::Done(_, 7))
    ));
}

/// 4.4a 版ごとの違い (C-36): `make`, `model` and `serial_number` from v2, `adaptive_sync`
/// from v4; the head and its modes are of the version bound.
#[test]
fn version_gate_make_model_serial_from_v2_and_adaptive_sync_from_v4() {
    for version in 1..=4 {
        let mut h = Harness::new();
        let (client, manager) = h.bound(version);
        let dp2 = &client.told_heads(manager)[0];
        assert_eq!(dp2.make.is_some(), version >= 2, "v{version}: make");
        assert_eq!(dp2.model.is_some(), version >= 2, "v{version}: model");
        assert_eq!(
            dp2.serial_number.is_some(),
            version >= 2,
            "v{version}: serial_number"
        );
        assert_eq!(
            dp2.adaptive_sync.is_some(),
            version >= 4,
            "v{version}: adaptive_sync"
        );
        // A change of adaptive sync is told to v4 only.
        let mut client = client;
        h.tell(|m| {
            m.set_adaptive_sync(DP2, true);
            m.done(8);
        });
        h.roundtrip(&mut client).expect("told");
        let told = client
            .output_management_events()
            .iter()
            .filter(|e| matches!(e, E::AdaptiveSync(_, true)))
            .count();
        assert_eq!(told, usize::from(version >= 4), "v{version}");
    }
}

/// 4.4 "変化": only what changed, then `done`; a head enabled is told its state.
#[test]
fn lifetime_output_head_changes_are_told_then_done() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let before = client.output_management_events().len();

    h.tell(|m| {
        m.set_position(DP2, 320, 0);
        m.set_enabled(HDMI, true);
        m.set_current_mode(HDMI, HDMI_60);
        m.set_position(HDMI, 0, 0);
        m.set_transform(HDMI, Transform::_90);
        m.set_scale(HDMI, 1.0);
        m.done(8);
    });
    h.roundtrip(&mut client).expect("told");

    let (dp2, hdmi) = two_heads(&client, manager);
    let hdmi_mode = modes_of(&client, manager, hdmi)[0];
    assert_eq!(
        &client.output_management_events()[before..],
        [
            E::Position(dp2, 320, 0),
            E::Enabled(hdmi, true),
            E::CurrentMode(hdmi, hdmi_mode),
            E::Position(hdmi, 0, 0),
            E::Transform(hdmi, 1),
            E::Scale(hdmi, 1.0),
            E::Done(manager, 8),
        ]
    );
}

/// 4.4 "head と mode の `finished`": a head that goes is told its modes' `finished`, its own,
/// then `done`; its objects are inert: they take `release` (v3) and nothing is an error.
#[test]
fn lifetime_output_head_gone_finishes_its_modes_then_itself_then_done() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(3);
    let (_, hdmi) = two_heads(&client, manager);
    let mode = modes_of(&client, manager, hdmi)[0];
    let before = client.output_management_events().len();

    h.tell(|m| {
        m.remove_head(HDMI);
        m.done(8);
    });
    h.roundtrip(&mut client).expect("told");

    assert_eq!(
        &client.output_management_events()[before..],
        [
            E::ModeFinished(mode),
            E::HeadFinished(hdmi),
            E::Done(manager, 8)
        ]
    );
    client.release_output_mode(mode);
    client.release_output_head(hdmi);
    h.roundtrip(&mut client)
        .expect("the inert objects are released");
    assert_eq!(h.count(HEADS), 1);
    assert_eq!(h.count(MODES), 2);
}

/// 4.4a: a head released (v3) is told nothing more, nor are its modes; another manager's
/// object of the same head still is.
#[test]
fn lifetime_output_head_released_is_told_nothing_more() {
    let mut h = Harness::new();
    let (mut client, first) = h.bound(4);
    let second = client.bind_output_manager(4).expect("a second manager");
    h.roundtrip(&mut client).expect("bound");
    let (dp2, _) = two_heads(&client, first);
    let (other, _) = two_heads(&client, second);
    client.release_output_head(dp2);
    h.roundtrip(&mut client).expect("released");
    let before = client.output_management_events().len();

    h.tell(|m| {
        m.set_position(DP2, 10, 0);
        m.remove_mode(DP2, DP2_30);
        m.done(8);
    });
    h.roundtrip(&mut client).expect("told");

    let told = &client.output_management_events()[before..];
    assert!(
        told.iter()
            .all(|e| !matches!(e, E::Position(head, ..) if *head == dp2))
    );
    assert!(told.contains(&E::Position(other, 10, 0)));
    let other_30 = modes_of(&client, second, other)[1];
    assert!(told.contains(&E::ModeFinished(other_30)));
    assert_eq!(
        told.iter()
            .filter(|e| matches!(e, E::ModeFinished(_)))
            .count(),
        1
    );
}

/// 4.4a: a mode its client released is never named by `current_mode` (the client would be
/// told of an object it destroyed).
#[test]
fn lifetime_output_mode_released_is_never_the_current_mode() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(3);
    let (dp2, _) = two_heads(&client, manager);
    let mode_30 = modes_of(&client, manager, dp2)[1];
    client.release_output_mode(mode_30);
    h.roundtrip(&mut client).expect("released");
    let before = client.output_management_events().len();

    h.tell(|m| {
        m.set_current_mode(DP2, DP2_30);
        m.done(8);
    });
    h.roundtrip(&mut client).expect("told");

    assert_eq!(
        &client.output_management_events()[before..],
        [E::Done(manager, 8)]
    );
}

/// 4.4 "`stop`": `finished` in the same dispatch; that manager's heads are told nothing more
/// (nor `done`), while its configuration made before still answers.
#[test]
fn lifetime_output_manager_stop_finishes_and_tells_nothing_more() {
    let mut h = Harness::new();
    h.fake.answer = Some(Answer::Succeeded);
    let (mut client, manager) = h.bound(4);
    let (configuration, _) = configured(&mut h, &mut client, manager, 7);
    client.stop_output_manager(manager);
    h.roundtrip(&mut client).expect("stopped");
    assert!(matches!(
        client.output_management_events().last(),
        Some(E::ManagerFinished(m)) if *m == manager
    ));
    let before = client.output_management_events().len();

    h.tell(|m| {
        m.set_position(DP2, 10, 0);
        m.remove_head(HDMI);
        m.add_head::<Fake>(HeadKey(1), facts("DP-4", "", "", ""));
        m.done(8);
    });
    client.apply_output_configuration(configuration);
    h.roundtrip(&mut client).expect("applied");

    assert_eq!(
        &client.output_management_events()[before..],
        [E::Succeeded(configuration)]
    );
}

/// 4.4 configuration の `destroy` (4.4a): destroyed before its answer, it is answered
/// nothing (an `apply` was handed over all the same), and its heads went with it.
#[test]
fn lifetime_output_configuration_destroyed_before_the_answer_gets_none() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let (configuration, _) = configured(&mut h, &mut client, manager, 7);
    client.apply_output_configuration(configuration);
    client.destroy_output_configuration(configuration);
    h.roundtrip(&mut client).expect("destroyed");
    let ask = h
        .fake
        .asks
        .last()
        .expect("the apply is handed over")
        .clone();
    assert_eq!(ask.kind, AskKind::Apply);
    assert!(!h.fake.management.is_live(ask.configuration));

    h.tell(|m| m.answer(ask.configuration, Answer::Succeeded));
    h.roundtrip(&mut client).expect("no error");

    assert!(client.configuration_answers(configuration).is_empty());
    assert_eq!(h.count(CONFIGURATIONS), 0);
}

/// 4.4a: destroying a configuration whose head lives destroys that head too (server side);
/// the client is not ended.
#[test]
fn lifetime_output_configuration_destroy_takes_its_live_heads() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let (configuration, head) = configured(&mut h, &mut client, manager, 7);
    client.set_output_head_position(head, 1, 2);
    client.destroy_output_configuration(configuration);
    h.roundtrip(&mut client)
        .expect("the configuration and its head are destroyed");
    assert_eq!(h.count(CONFIGURATIONS), 0);
}

/// 4.4a configuration-head "親が使われた": once the configuration was applied, its heads'
/// requests are ignored (no error, nothing recorded).
#[test]
fn lifetime_output_configuration_head_of_a_used_configuration_ignores_requests() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let (configuration, head) = configured(&mut h, &mut client, manager, 7);
    client.test_output_configuration(configuration);
    h.roundtrip(&mut client).expect("tested");
    client.set_output_head_scale(head, 2.0);
    client.set_output_head_scale(head, 2.0);
    h.roundtrip(&mut client).expect("ignored");
    let ask = &h.fake.asks[0];
    assert_eq!(ask.kind, AskKind::Test);
    assert_eq!(ask.heads[0].wanted, Some(AskedSettings::default()));
}

/// What the handler is handed: each head in order (enabled with what was set, or disabled),
/// the serial the configuration was made at, whether it names every head; answers go to
/// the configuration.
#[test]
fn an_apply_hands_over_what_the_configuration_asks() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let (dp2, _) = two_heads(&client, manager);
    let mode_30 = modes_of(&client, manager, dp2)[1];
    let (configuration, head) = configured(&mut h, &mut client, manager, 7);
    client.set_output_head_mode(head, mode_30);
    client.set_output_head_position(head, 5, 6);
    client.set_output_head_transform(head, 3);
    client.set_output_head_scale(head, 1.25);
    client.set_output_head_adaptive_sync(head, 1);
    client.apply_output_configuration(configuration);
    h.roundtrip(&mut client).expect("applied");

    assert_eq!(
        h.fake.asks,
        [ConfigurationAsk {
            configuration: h.fake.asks[0].configuration,
            kind: AskKind::Apply,
            used: false,
            made_at: 7,
            names_every_head: true,
            heads: vec![
                AskedHead {
                    head: HeadRef::Live(DP2),
                    wanted: Some(AskedSettings {
                        mode: Some(AskedMode::Listed(DP2_30)),
                        position: Some((5, 6)),
                        transform: Some(Transform::_270),
                        scale: Some(1.25),
                        adaptive_sync: Some(true),
                    }),
                },
                AskedHead {
                    head: HeadRef::Live(HDMI),
                    wanted: None,
                },
            ],
        }]
    );
    for (answer, told) in [
        (Answer::Succeeded, E::Succeeded(configuration)),
        (Answer::Failed, E::Failed(configuration)),
        (Answer::Cancelled, E::Cancelled(configuration)),
    ] {
        let id = h.fake.asks[0].configuration;
        h.tell(|m| m.answer(id, answer));
        h.roundtrip(&mut client).expect("answered");
        assert_eq!(
            client.configuration_answers(configuration).last(),
            Some(&told)
        );
    }
}

/// A configuration that leaves a head out is handed over as not naming every head; a
/// well-formed custom mode is taken as asked (the handler refuses it).
#[test]
fn a_configuration_that_leaves_a_head_out_says_so() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let (dp2, _) = two_heads(&client, manager);
    let configuration = client.create_output_configuration(manager, 6);
    let head = client.enable_output_head(configuration, dp2);
    client.set_output_head_custom_mode(head, 640, 480, 0);
    client.test_output_configuration(configuration);
    h.roundtrip(&mut client).expect("tested");
    let ask = &h.fake.asks[0];
    assert!(!ask.names_every_head);
    assert_eq!(ask.made_at, 6);
    assert_eq!(
        ask.heads[0].wanted.and_then(|w| w.mode),
        Some(AskedMode::Custom {
            width: 640,
            height: 480,
            refresh_mhz: 0
        })
    );
    let id = ask.configuration;
    h.tell(|m| m.answer(id, Answer::UnconfiguredHead));
    assert_eq!(
        error_of(h.roundtrip(&mut client)),
        (CONFIGURATION.into(), 2),
        "unconfigured_head"
    );
}

/// 4.4 `enable_head` / `disable_head`: the same head twice is `already_configured_head`,
/// whichever of the client's managers its object is of (ADR-030 decision 23).
#[test]
fn errors_a_head_configured_twice_is_already_configured_head() {
    for second in ["enable", "disable", "other manager"] {
        let mut h = Harness::new();
        let (mut client, manager) = h.bound(4);
        let other = client.bind_output_manager(4).expect("another manager");
        h.roundtrip(&mut client).expect("bound");
        let (dp2, _) = two_heads(&client, manager);
        let (other_dp2, _) = two_heads(&client, other);
        let configuration = client.create_output_configuration(manager, 7);
        client.enable_output_head(configuration, dp2);
        match second {
            "enable" => {
                client.enable_output_head(configuration, dp2);
            }
            "disable" => client.disable_output_head(configuration, dp2),
            _ => client.disable_output_head(configuration, other_dp2),
        }
        assert_eq!(
            error_of(h.roundtrip(&mut client)),
            (CONFIGURATION.into(), 1),
            "{second}"
        );
    }
}

/// ADR-030 decision 23: a head object of another manager of the client names the same head.
#[test]
fn a_head_of_another_manager_names_the_same_head() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let other = client.bind_output_manager(4).expect("another manager");
    h.roundtrip(&mut client).expect("bound");
    let (_, hdmi) = two_heads(&client, manager);
    let (other_dp2, _) = two_heads(&client, other);
    let configuration = client.create_output_configuration(manager, 7);
    client.enable_output_head(configuration, other_dp2);
    client.disable_output_head(configuration, hdmi);
    client.apply_output_configuration(configuration);
    h.roundtrip(&mut client).expect("applied");
    let ask = &h.fake.asks[0];
    assert!(ask.names_every_head);
    assert_eq!(ask.heads[0].head, HeadRef::Live(DP2));
}

/// 4.4 `set_*`: an attribute set twice is `already_set` (`set_mode` and `set_custom_mode`
/// one attribute).
#[test]
fn errors_an_attribute_set_twice_is_already_set() {
    type Set = fn(&mut TestClient, crate::testkit::client::ClientConfigurationHead, ClientMode);
    let cases: [(&str, Set, Set); 6] = [
        (
            "mode, mode",
            |c, h, m| c.set_output_head_mode(h, m),
            |c, h, m| c.set_output_head_mode(h, m),
        ),
        (
            "mode, custom",
            |c, h, m| c.set_output_head_mode(h, m),
            |c, h, _| c.set_output_head_custom_mode(h, 640, 480, 0),
        ),
        (
            "position",
            |c, h, _| c.set_output_head_position(h, 0, 0),
            |c, h, _| c.set_output_head_position(h, 1, 1),
        ),
        (
            "transform",
            |c, h, _| c.set_output_head_transform(h, 0),
            |c, h, _| c.set_output_head_transform(h, 1),
        ),
        (
            "scale",
            |c, h, _| c.set_output_head_scale(h, 1.0),
            |c, h, _| c.set_output_head_scale(h, 2.0),
        ),
        (
            "adaptive sync",
            |c, h, _| c.set_output_head_adaptive_sync(h, 0),
            |c, h, _| c.set_output_head_adaptive_sync(h, 1),
        ),
    ];
    for (name, first, second) in cases {
        let mut h = Harness::new();
        let (mut client, manager) = h.bound(4);
        let (dp2, _) = two_heads(&client, manager);
        let mode = modes_of(&client, manager, dp2)[0];
        let (_, head) = configured(&mut h, &mut client, manager, 7);
        first(&mut client, head, mode);
        h.roundtrip(&mut client).expect("the first is taken");
        second(&mut client, head, mode);
        assert_eq!(
            error_of(h.roundtrip(&mut client)),
            (CONFIGURATION_HEAD.into(), 1),
            "{name}"
        );
    }
}

/// 4.4: a live mode of another head is `invalid_mode`.
#[test]
fn errors_a_live_mode_of_another_head_is_invalid_mode() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let (_, hdmi) = two_heads(&client, manager);
    let hdmi_mode = modes_of(&client, manager, hdmi)[0];
    let (_, head) = configured(&mut h, &mut client, manager, 7);
    client.set_output_head_mode(head, hdmi_mode);
    assert_eq!(
        error_of(h.roundtrip(&mut client)),
        (CONFIGURATION_HEAD.into(), 2)
    );
}

/// ADR-030 decision 19: a mode that went (`finished`) is no error; the handler is handed it
/// as gone (the serial went on with it, so the configuration is cancelled or fails).
#[test]
fn lifetime_output_mode_gone_is_taken_as_gone() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let (dp2, _) = two_heads(&client, manager);
    let mode_30 = modes_of(&client, manager, dp2)[1];
    h.tell(|m| m.remove_mode(DP2, DP2_30));
    let (configuration, head) = configured(&mut h, &mut client, manager, 7);
    client.set_output_head_mode(head, mode_30);
    client.apply_output_configuration(configuration);
    h.roundtrip(&mut client).expect("no error");
    assert_eq!(
        h.fake.asks[0].heads[0].wanted.and_then(|w| w.mode),
        Some(AskedMode::Gone)
    );
}

/// ADR-030 decision 19: a head that went (inert) is no error in a configuration; it is
/// handed over as gone, and does not count for the heads of the configuration's serial.
#[test]
fn lifetime_output_head_gone_is_named_as_gone() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let (dp2, hdmi) = two_heads(&client, manager);
    h.tell(|m| {
        m.remove_head(HDMI);
        m.done(8);
    });
    h.roundtrip(&mut client).expect("told");
    let configuration = client.create_output_configuration(manager, 8);
    client.enable_output_head(configuration, dp2);
    client.enable_output_head(configuration, hdmi);
    client.apply_output_configuration(configuration);
    h.roundtrip(&mut client).expect("no error");
    let ask = &h.fake.asks[0];
    assert!(ask.names_every_head);
    assert_eq!(ask.heads[1].head, HeadRef::Gone);
}

/// 4.4: a custom mode without a positive size or with a negative refresh is
/// `invalid_custom_mode`.
#[test]
fn errors_a_malformed_custom_mode_is_invalid_custom_mode() {
    for (w, ht, r) in [(0, 480, 0), (640, 0, 0), (640, 480, -1), (-1, 480, 60_000)] {
        let mut h = Harness::new();
        let (mut client, manager) = h.bound(4);
        let (_, head) = configured(&mut h, &mut client, manager, 7);
        client.set_output_head_custom_mode(head, w, ht, r);
        assert_eq!(
            error_of(h.roundtrip(&mut client)),
            (CONFIGURATION_HEAD.into(), 3),
            "{w}x{ht}@{r}"
        );
    }
}

/// 4.4: a transform outside wl_output's is `invalid_transform`, a scale not above 0
/// `invalid_scale`, an adaptive sync state outside its enum `invalid_adaptive_sync_state`.
#[test]
fn errors_values_outside_their_ranges() {
    type Set = fn(&mut TestClient, crate::testkit::client::ClientConfigurationHead);
    let cases: [(&str, Set, u32); 4] = [
        ("transform 8", |c, h| c.set_output_head_transform(h, 8), 4),
        ("scale 0", |c, h| c.set_output_head_scale(h, 0.0), 5),
        ("scale -1", |c, h| c.set_output_head_scale(h, -1.0), 5),
        (
            "adaptive sync 2",
            |c, h| c.set_output_head_adaptive_sync(h, 2),
            6,
        ),
    ];
    for (name, set, code) in cases {
        let mut h = Harness::new();
        let (mut client, manager) = h.bound(4);
        let (_, head) = configured(&mut h, &mut client, manager, 7);
        set(&mut client, head);
        assert_eq!(
            error_of(h.roundtrip(&mut client)),
            (CONFIGURATION_HEAD.into(), code),
            "{name}"
        );
    }
}

/// 4.4 "`apply` / `test` の後の要求": `enable_head` after an `apply` is `already_used` (its
/// new object initialized first: no panic), and so is `disable_head`; a second `apply` is
/// handed over as used (the handler answers `already_used`).
#[test]
fn errors_requests_after_a_use_are_already_used() {
    for after in ["enable", "disable", "apply"] {
        let mut h = Harness::new();
        h.fake.answer = Some(Answer::Succeeded);
        let (mut client, manager) = h.bound(4);
        let (dp2, hdmi) = two_heads(&client, manager);
        let (configuration, _) = configured(&mut h, &mut client, manager, 7);
        client.apply_output_configuration(configuration);
        h.roundtrip(&mut client).expect("applied");
        match after {
            "enable" => {
                client.enable_output_head(configuration, dp2);
            }
            "disable" => client.disable_output_head(configuration, hdmi),
            _ => client.apply_output_configuration(configuration),
        }
        assert_eq!(
            error_of(h.roundtrip(&mut client)),
            (CONFIGURATION.into(), 3),
            "{after}"
        );
    }
}

/// ADR-005: every object is counted, and the counts go back to 0 when the client goes.
#[test]
fn lifetime_census_goes_back_to_zero_when_the_client_goes() {
    let mut h = Harness::new();
    let (mut client, manager) = h.bound(4);
    let _second = client.bind_output_manager(2).expect("another manager");
    let (configuration, _) = configured(&mut h, &mut client, manager, 7);
    let _ = configuration;
    h.roundtrip(&mut client).expect("bound");
    assert_eq!(h.count(HEADS), 4);
    assert_eq!(h.count(MODES), 6);
    assert_eq!(h.count(CONFIGURATIONS), 1);

    drop(client);
    for _ in 0..10 {
        h.display
            .dispatch_clients(&mut h.fake)
            .expect("the display dispatches");
        h.display.flush_clients().expect("flushed");
    }

    assert_eq!(
        (h.count(HEADS), h.count(MODES), h.count(CONFIGURATIONS)),
        (0, 0, 0)
    );
}

const MANAGER: &str = "zwlr_output_manager_v1";
const HEAD: &str = "zwlr_output_head_v1";
const MODE: &str = "zwlr_output_mode_v1";

/// What this module sends and takes at each version (m6-plan 4.4a): an event sent to every
/// version is from 1, one its sender gates is from the gate the sender reads, and a request
/// is from the version the backend takes it. A mode is of its head's version (the XML's
/// mode interface stops at 3, with nothing newer than 3).
const GATES: [GateRow; 41] = [
    (MANAGER, Event("head"), Since(1)),
    (MANAGER, Event("done"), Since(1)),
    (MANAGER, Event("finished"), Since(1)),
    (
        MANAGER,
        Request("create_configuration"),
        Since(manager::REQ_CREATE_CONFIGURATION_SINCE),
    ),
    (MANAGER, Request("stop"), Since(manager::REQ_STOP_SINCE)),
    (HEAD, Event("name"), Since(1)),
    (HEAD, Event("description"), Since(1)),
    (HEAD, Event("physical_size"), Since(1)),
    (HEAD, Event("mode"), Since(1)),
    (HEAD, Event("enabled"), Since(1)),
    (HEAD, Event("current_mode"), Since(1)),
    (HEAD, Event("position"), Since(1)),
    (HEAD, Event("transform"), Since(1)),
    (HEAD, Event("scale"), Since(1)),
    (HEAD, Event("finished"), Since(1)),
    // `announce` gates the three on `make`'s version.
    (HEAD, Event("make"), Since(head::EVT_MAKE_SINCE)),
    (HEAD, Event("model"), Since(head::EVT_MAKE_SINCE)),
    (HEAD, Event("serial_number"), Since(head::EVT_MAKE_SINCE)),
    // `announce` and `set_adaptive_sync`.
    (
        HEAD,
        Event("adaptive_sync"),
        Since(head::EVT_ADAPTIVE_SYNC_SINCE),
    ),
    (
        HEAD,
        Enum("adaptive_sync_state"),
        Since(head::EVT_ADAPTIVE_SYNC_SINCE),
    ),
    (HEAD, Request("release"), Since(head::REQ_RELEASE_SINCE)),
    (MODE, Event("size"), Since(1)),
    (MODE, Event("refresh"), Since(1)),
    (MODE, Event("preferred"), Since(1)),
    (MODE, Event("finished"), Since(1)),
    (MODE, Request("release"), Since(mode::REQ_RELEASE_SINCE)),
    (CONFIGURATION, Event("succeeded"), Since(1)),
    (CONFIGURATION, Event("failed"), Since(1)),
    (CONFIGURATION, Event("cancelled"), Since(1)),
    (
        CONFIGURATION,
        Request("enable_head"),
        Since(configuration::REQ_ENABLE_HEAD_SINCE),
    ),
    (
        CONFIGURATION,
        Request("disable_head"),
        Since(configuration::REQ_DISABLE_HEAD_SINCE),
    ),
    (
        CONFIGURATION,
        Request("apply"),
        Since(configuration::REQ_APPLY_SINCE),
    ),
    (
        CONFIGURATION,
        Request("test"),
        Since(configuration::REQ_TEST_SINCE),
    ),
    (
        CONFIGURATION,
        Request("destroy"),
        Since(configuration::REQ_DESTROY_SINCE),
    ),
    (
        CONFIGURATION_HEAD,
        Request("set_mode"),
        Since(configuration_head::REQ_SET_MODE_SINCE),
    ),
    (
        CONFIGURATION_HEAD,
        Request("set_custom_mode"),
        Since(configuration_head::REQ_SET_CUSTOM_MODE_SINCE),
    ),
    (
        CONFIGURATION_HEAD,
        Request("set_position"),
        Since(configuration_head::REQ_SET_POSITION_SINCE),
    ),
    (
        CONFIGURATION_HEAD,
        Request("set_transform"),
        Since(configuration_head::REQ_SET_TRANSFORM_SINCE),
    ),
    (
        CONFIGURATION_HEAD,
        Request("set_scale"),
        Since(configuration_head::REQ_SET_SCALE_SINCE),
    ),
    (
        CONFIGURATION_HEAD,
        Request("set_adaptive_sync"),
        Since(configuration_head::REQ_SET_ADAPTIVE_SYNC_SINCE),
    ),
    // Posted by `set_adaptive_sync` alone.
    (
        CONFIGURATION_HEAD,
        Entry("error", "invalid_adaptive_sync_state"),
        Since(configuration_head::REQ_SET_ADAPTIVE_SYNC_SINCE),
    ),
];

/// ADR-030 decision 2 (C-36): every event, request and newer enum and entry, at each
/// version from 1 to the global's, against the XML's copy (wayland-protocols-wlr 0.3.12).
#[test]
fn version_gate_every_event_request_and_entry_against_the_xml() {
    let xml = ProtocolXml::read(&OUTPUT_MANAGEMENT);
    assert_eq!(xml.gate_mismatches(VERSION, &GATES), Vec::<String>::new());
}

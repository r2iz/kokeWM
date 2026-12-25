// SPDX-License-Identifier: GPL-3.0-or-later
//! The leases against the fake KMS device and a client on the wire (no GPU): the tests say
//! what the desktop drives, as the session does, and serve the leases as its iterations do.

use std::collections::BTreeSet;
use std::time::Duration;

use koke_resource::census::Census;
use koke_time::MonoTime;
use smithay::reexports::rustix::io::Errno;

use super::{ASK_AGAIN, Desktop, LeaseRules, Leases, Served, shows_desktop};
use crate::app::profiles::{OutputWishes, Overrides, Profiles};
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::color::{
    Colorspace, ConnectorColorState, ConnectorColors as _, HdrStaticMetadata,
};
use crate::backend::tty::device_test::DeviceTestKms;
use crate::backend::tty::kms::KmsSession as _;
use crate::backend::tty::lease::{LeaseHead, LeaseKms as _, LeaseNumber};
use crate::output::configure::HeadIdentity;
use crate::testkit::client::{
    ClientLease, ClientLeaseConnector, LeaseAnswer, LeaseTold, TestClient,
};
use crate::testkit::fake_tty::{CRTCS, FakeKms, dp2_connector, dp4_connector, hdmi_a2_connector};
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

const GLOBAL: &str = "wp_drm_lease_device_v1";
const LINGER: Duration = Duration::from_secs(5);
const DP4: u32 = 535;
const DP2: u32 = 521;

const GRANTED: LeaseAnswer = LeaseAnswer::Granted;
const FINISHED: LeaseAnswer = LeaseAnswer::Finished;

fn at(ms: u64) -> MonoTime {
    MonoTime::from_since_origin(Duration::from_millis(ms))
}

/// DP-4 with a VR headset.
fn headset() -> HeadFacts {
    let mut connector = dp4_connector();
    connector.non_desktop = true;
    let mut facts = HeadFacts::read(connector, None);
    facts.identity.make = "VRC".into();
    facts.identity.model = "Headset".into();
    facts
}

fn hdmi() -> HeadFacts {
    HeadFacts::read(hdmi_a2_connector(), None)
}

fn dp2() -> HeadFacts {
    HeadFacts::read(dp2_connector(), None)
}

fn unplugged(mut facts: HeadFacts) -> HeadFacts {
    facts.connector.connected = false;
    facts
}

fn nobody(_: &HeadIdentity) -> bool {
    false
}

/// Whether one of `left` is not on `connector`, whose monitor is off.
fn any_but(connector: &str, left: &[HeadFacts]) -> bool {
    left.iter().any(|f| f.identity.connector != connector)
}

const DEFAULTS: LeaseRules<'static> = LeaseRules {
    chosen: None,
    listed: &[],
    claimed: &nobody,
    shows_desktop: &|left| !left.is_empty(),
};

const IGNORED: &str = "[lease] connectors would leave the desktop without a monitor; it is ignored";

fn said(log: &CapturedLog, message: &str) -> bool {
    !log.lines(message).is_empty()
}

fn left(read: Vec<HeadFacts>, rules: LeaseRules<'_>) -> Vec<String> {
    let (_, left) = Leases::new(read, rules, LINGER);
    left.into_iter().map(|f| f.connector.name).collect()
}

#[test]
fn a_headset_is_not_the_desktops_unless_outputs_toml_or_the_command_line_claims_it() {
    let read = || vec![hdmi(), dp2(), headset()];
    assert_eq!(left(read(), DEFAULTS), ["HDMI-A-2", "DP-2"]);
    let claimed = LeaseRules {
        claimed: &|identity| identity.make == "VRC",
        ..DEFAULTS
    };
    assert_eq!(left(read(), claimed), ["HDMI-A-2", "DP-2", "DP-4"]);
    let chosen = LeaseRules {
        chosen: Some("DP-4"),
        ..DEFAULTS
    };
    assert_eq!(left(read(), chosen), ["HDMI-A-2", "DP-2", "DP-4"]);
}

#[test]
fn a_listed_connector_is_not_the_desktops_whatever_outputs_toml_says() {
    let listed = ["DP-2".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        claimed: &|_| true,
        ..DEFAULTS
    };
    assert_eq!(left(vec![hdmi(), dp2()], rules), ["HDMI-A-2"]);
    let chosen = LeaseRules {
        chosen: Some("DP-2"),
        ..rules
    };
    assert_eq!(left(vec![hdmi(), dp2()], chosen), ["HDMI-A-2", "DP-2"]);
}

#[test]
fn a_list_that_leaves_the_desktop_no_monitor_is_ignored_with_a_warning() {
    let listed = ["DP-2".to_owned(), "DP-9".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        ..DEFAULTS
    };
    let (names, log) = capture(|| left(vec![unplugged(hdmi()), dp2(), headset()], rules));
    assert_eq!(names, ["HDMI-A-2", "DP-2"]);
    assert!(said(
        &log,
        "[lease] connectors names no connector of the KMS device"
    ));
    assert!(said(&log, IGNORED));
}

/// One `outputs.toml` leaves off lights nothing: the session would end without a head.
#[test]
fn a_monitor_that_is_off_does_not_count_as_one_left() {
    let listed = ["DP-2".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        shows_desktop: &|left| any_but("HDMI-A-2", left),
        ..DEFAULTS
    };
    let (names, log) = capture(|| left(vec![hdmi(), dp2()], rules));
    assert_eq!(names, ["HDMI-A-2", "DP-2"]);
    assert!(said(&log, IGNORED));
}

/// The monitor left would be black without the listed one it mirrors: there would be no desktop,
/// and no way to unlock it.
#[test]
fn a_mirror_that_would_be_black_does_not_count_as_a_monitor_left() {
    let listed = ["DP-2".to_owned()];
    for (fallback, names) in [
        ("black", &["HDMI-A-2", "DP-2"][..]),
        ("normal", &["HDMI-A-2"][..]),
    ] {
        let saved = Profiles::parse(&format!(
            "[[output]]\nmatch = {{ connector = \"HDMI-A-2\" }}\nmirror = \"DP-2\"\n\
             mirror_fallback = \"{fallback}\"\n"
        ))
        .expect("valid");
        let wishes = OutputWishes::new(None, saved, Overrides::default());
        let rules = LeaseRules {
            listed: &listed,
            shows_desktop: &|left| shows_desktop(&wishes, left),
            ..DEFAULTS
        };
        assert_eq!(left(vec![hdmi(), dp2()], rules), names, "{fallback}");
    }
}

/// The list is read while the only monitor looks unplugged (switched off, behind a KVM switch),
/// and would take it as it comes back. A monitor beside it keeps the list.
#[test]
fn a_list_read_without_a_monitor_is_judged_as_one_comes() {
    let listed = ["DP-2".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        ..DEFAULTS
    };
    let gone = || vec![unplugged(dp2()), unplugged(hdmi())];

    let (mut leases, _) = Leases::new(vec![dp2(), unplugged(hdmi())], DEFAULTS, LINGER);
    leases.connectors_read(gone(), DEFAULTS);
    leases.rules_read(rules);
    let (left, log) = capture(|| leases.connectors_read(vec![dp2(), unplugged(hdmi())], rules));
    assert!(left.iter().any(|f| f.connector.id == DP2), "{left:?}");
    assert!(leases.aside.is_empty());
    assert!(said(&log, IGNORED), "{log:?}");

    let (mut leases, _) = Leases::new(vec![dp2(), unplugged(hdmi())], DEFAULTS, LINGER);
    leases.connectors_read(gone(), DEFAULTS);
    leases.rules_read(rules);
    let left = leases.connectors_read(vec![dp2(), hdmi()], rules);
    assert!(left.iter().all(|f| f.connector.id != DP2), "{left:?}");
    assert_eq!(leases.aside.len(), 1);

    let turned_off = LeaseRules {
        shows_desktop: &|left| any_but("DP-2", left),
        ..rules
    };
    let (mut leases, _) = Leases::new(vec![dp2()], turned_off, LINGER);
    assert_eq!(leases.aside.len(), 1, "the desktop would not light it");
    assert_eq!(leases.rules_read(rules), Some(vec![dp2()]));
}

/// A list that was ignored applies once another monitor is there and the configuration is
/// read again; one that applies is not taken back as that monitor goes.
#[test]
fn an_ignored_list_is_judged_again_as_the_configuration_is_read_again() {
    let listed = ["DP-2".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        ..DEFAULTS
    };
    let (mut leases, left) = Leases::new(vec![unplugged(hdmi()), dp2()], rules, LINGER);
    assert_eq!(left.len(), 2, "ignored");
    let left = leases.connectors_read(vec![hdmi(), dp2()], rules);
    assert_eq!(left.len(), 2, "still ignored");
    assert_eq!(leases.rules_read(rules), Some(vec![hdmi()]));
    let alone = leases.connectors_read(vec![unplugged(hdmi()), dp2()], rules);
    assert_eq!(alone, [unplugged(hdmi())]);
    assert_eq!(leases.rules_read(rules), None);
}

/// A session's leases on the fake device, the fixture's state and a client of it.
struct Rig {
    journal: TtyJournal,
    kms: FakeKms,
    leases: Leases,
    fixture: Fixture,
    client: TestClient,
    /// The desktop's heads: each connector, and the CRTC that drives it.
    heads: Vec<(u32, Option<u32>)>,
    now: MonoTime,
}

impl Rig {
    /// The connectors `read`, with HDMI-A-2 driven on the first CRTC.
    fn new(read: Vec<HeadFacts>, rules: LeaseRules<'_>) -> Self {
        let journal = TtyJournal::new();
        let mut kms = FakeKms::new(journal.clone(), DeviceState::new(), &Census::default());
        kms.set_connectors(read.iter().map(|f| f.connector.clone()).collect());
        let (leases, _) = Leases::new(read, rules, LINGER);
        let mut fixture = Fixture::new().expect("a fixture");
        let client = fixture.connect().expect("a client");
        let mut rig = Self {
            journal,
            kms,
            leases,
            fixture,
            client,
            heads: vec![(hdmi().connector.id, Some(CRTCS[0]))],
            now: at(1000),
        };
        rig.serve();
        rig.roundtrip();
        rig.roundtrip();
        rig.serve();
        rig.roundtrip();
        rig
    }

    fn with_headset() -> Self {
        Self::new(vec![hdmi(), dp2(), headset()], DEFAULTS)
    }

    fn serve_while(&mut self, active: bool) -> Served {
        let heads: BTreeSet<u32> = self.heads.iter().map(|&(head, _)| head).collect();
        let crtcs: BTreeSet<u32> = self.heads.iter().filter_map(|&(_, crtc)| crtc).collect();
        let desktop = Desktop {
            active,
            heads: &heads,
            crtcs: &crtcs,
            now: self.now,
        };
        self.leases
            .serve(self.fixture.state_mut(), &mut self.kms, desktop)
    }

    fn serve(&mut self) -> Served {
        self.serve_while(true)
    }

    fn roundtrip(&mut self) {
        self.fixture
            .roundtrip(&mut self.client)
            .expect("a roundtrip");
    }

    /// The client asks for `connectors`, and the session answers.
    fn ask(&mut self, connectors: &[usize]) -> ClientLease {
        let connectors: Vec<_> = connectors
            .iter()
            .copied()
            .map(ClientLeaseConnector)
            .collect();
        let lease = self.client.ask_lease(&connectors).expect("a request");
        self.roundtrip();
        self.serve();
        self.roundtrip();
        lease
    }

    /// The connectors a client that binds the device now is offered.
    fn offered(&mut self) -> Vec<String> {
        let mut client = self.fixture.connect().expect("a client");
        self.fixture.roundtrip(&mut client).expect("a roundtrip");
        self.serve();
        self.fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .take_lease_told()
            .into_iter()
            .filter_map(|told| match told {
                LeaseTold::Offered(_, name, _, _) => Some(name),
                _ => None,
            })
            .collect()
    }

    fn is_listed(&mut self) -> bool {
        let client = self.fixture.connect().expect("a client");
        client.global_version(GLOBAL).is_some()
    }
}

fn leased(connector: u32, crtc: u32) -> TtyEntry {
    TtyEntry::Lease { connector, crtc }
}

fn ended(number: u32, refused: bool) -> TtyEntry {
    TtyEntry::EndLease { number, refused }
}

fn revoked(lessee: u32) -> TtyEntry {
    TtyEntry::RevokeLease { lessee }
}

#[test]
fn the_global_is_there_while_a_headset_is_leased_or_not() {
    let mut rig = Rig::new(vec![hdmi(), dp2()], DEFAULTS);
    assert!(!rig.is_listed(), "nothing to lease");
    assert!(rig.leases.is_idle(rig.fixture.state_mut()));

    rig.leases
        .connectors_read(vec![hdmi(), dp2(), headset()], DEFAULTS);
    rig.serve();
    assert!(rig.is_listed());
    assert_eq!(rig.offered(), ["DP-4"]);
    rig.client = rig.fixture.connect().expect("a client");
    rig.roundtrip();
    rig.serve();
    rig.roundtrip();
    let lease = rig.ask(&[0]);
    assert_eq!(rig.client.lease_answers(lease), [GRANTED]);
    assert!(rig.is_listed(), "also while its only connector is leased");
    assert!(rig.offered().is_empty());

    assert_eq!(rig.leases.deadline(), None);
    rig.leases
        .connectors_read(vec![hdmi(), dp2(), unplugged(headset())], DEFAULTS);
    rig.serve();
    assert!(!rig.is_listed());
    let due = rig.now.checked_add(LINGER).expect("a time");
    assert_eq!(rig.leases.deadline(), Some(due));
    rig.leases.remove_due_globals(rig.fixture.state(), due);
    assert_eq!(rig.leases.deadline(), None);
}

#[test]
fn a_lease_gets_a_crtc_nothing_drives_and_its_connector_is_withdrawn() {
    let mut rig = Rig::with_headset();
    assert_eq!(
        rig.client.take_lease_told(),
        [
            LeaseTold::Fd,
            LeaseTold::Offered(
                ClientLeaseConnector(0),
                "DP-4".into(),
                "VRC Headset".into(),
                DP4
            ),
            LeaseTold::Done
        ]
    );
    rig.heads.push((DP2, Some(CRTCS[1])));
    let lease = rig.ask(&[0]);
    assert_eq!(rig.client.lease_answers(lease), [GRANTED]);
    assert_eq!(rig.journal.take(), [leased(DP4, CRTCS[2])]);
    assert_eq!(rig.kms.leased_crtcs(), [CRTCS[2]].into());
    assert_eq!(
        rig.client.take_lease_told(),
        [
            LeaseTold::Withdrawn(ClientLeaseConnector(0)),
            LeaseTold::Done
        ]
    );
    let again = rig.ask(&[0]);
    assert_eq!(rig.client.lease_answers(again), [FINISHED]);
}

#[test]
fn a_lease_no_crtc_is_left_for_is_refused_and_the_log_says_why() {
    let mut rig = Rig::with_headset();
    rig.heads = CRTCS.map(|crtc| (crtc + 1000, Some(crtc))).to_vec();
    let (lease, log) = capture(|| rig.ask(&[0]));
    assert_eq!(rig.client.lease_answers(lease), [FINISHED]);
    assert!(said(
        &log,
        "a DRM lease is refused: no CRTC is left for a connector; disable a monitor to free one"
    ));
    assert_eq!(rig.journal.take(), []);

    rig.heads.truncate(3);
    let lease = rig.ask(&[0]);
    assert_eq!(rig.client.lease_answers(lease), [GRANTED]);
    assert_eq!(rig.journal.take(), [leased(DP4, CRTCS[3])]);
}

#[test]
fn a_lease_the_kernel_refuses_is_finished_and_the_connector_stays_on_offer() {
    let mut rig = Rig::with_headset();
    rig.kms.refuse_next_lease(Errno::BUSY);
    let (lease, log) = capture(|| rig.ask(&[0]));
    assert_eq!(rig.client.lease_answers(lease), [FINISHED]);
    assert!(said(&log, "a DRM lease is refused"));
    let lease = rig.ask(&[0]);
    assert_eq!(rig.client.lease_answers(lease), [GRANTED]);
}

/// Two connectors in one lease each get a CRTC; of two leases of one connector asked for in
/// one iteration, one is made.
#[test]
fn connectors_and_crtcs_are_leased_once() {
    let listed = ["DP-2".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        ..DEFAULTS
    };
    let mut rig = Rig::new(vec![hdmi(), dp2(), headset()], rules);
    let both = rig.ask(&[0, 1]);
    assert_eq!(rig.client.lease_answers(both), [GRANTED]);
    let mut journal = rig.journal.take();
    journal.sort_by_key(|entry| format!("{entry:?}"));
    assert_eq!(journal.len(), 2);
    assert_eq!(rig.kms.leased_crtcs().len(), 2);
    rig.client.destroy_lease(both);
    rig.roundtrip();
    assert!(rig.serve().freed);
    rig.roundtrip();

    let first = rig
        .client
        .ask_lease(&[ClientLeaseConnector(2)])
        .expect("a request");
    let second = rig.ask(&[2]);
    assert_eq!(rig.client.lease_answers(first), [GRANTED]);
    assert_eq!(rig.client.lease_answers(second), [FINISHED]);
}

#[test]
fn a_lease_its_client_destroys_is_revoked_cleaned_and_offered_again() {
    let mut rig = Rig::with_headset();
    let lease = rig.ask(&[0]);
    let fd = rig.client.take_lease_fd(lease).expect("the lease's fd");
    rig.kms.lessee_lights();
    rig.client.take_lease_told();
    rig.journal.take();

    rig.client.destroy_lease(lease);
    rig.roundtrip();
    assert_eq!(
        rig.serve(),
        Served {
            took: false,
            freed: true
        }
    );
    rig.roundtrip();
    assert_eq!(rig.journal.take(), [ended(1, false)]);
    assert!(rig.kms.lit_by_lessees().is_empty(), "the CRTC is off");
    assert!(rig.kms.leased_crtcs().is_empty());
    assert_eq!(
        rig.client.take_lease_told(),
        [
            LeaseTold::Offered(
                ClientLeaseConnector(1),
                "DP-4".into(),
                "VRC Headset".into(),
                DP4
            ),
            LeaseTold::Done
        ]
    );
    drop(fd);
    let again = rig.ask(&[1]);
    assert_eq!(rig.client.lease_answers(again), [GRANTED]);
}

#[test]
fn a_lease_ends_with_its_client() {
    let mut rig = Rig::with_headset();
    rig.ask(&[0]);
    rig.kms.lessee_lights();
    rig.journal.take();
    let other = rig.fixture.connect().expect("a client");
    drop(std::mem::replace(&mut rig.client, other));
    rig.roundtrip();
    assert!(rig.serve().freed);
    assert_eq!(rig.journal.take(), [ended(1, false)]);
    assert!(rig.kms.lit_by_lessees().is_empty());
}

/// The kernel says that a lessee closed its fd as a change of the device: the connectors are
/// read again.
#[test]
fn a_lease_whose_fd_its_client_closed_is_over() {
    let mut rig = Rig::with_headset();
    let lease = rig.ask(&[0]);
    rig.leases.device_changed();
    assert_eq!(rig.serve(), Served::default(), "it lives");

    drop(rig.client.take_lease_fd(lease));
    rig.leases.device_changed();
    rig.kms.refuse_looks(true);
    let (served, log) = capture(|| rig.serve());
    assert_eq!(served, Served::default(), "not known yet");
    assert!(said(&log, "the DRM leases cannot be listed; trying again"));
    rig.kms.refuse_looks(false);
    assert_eq!(rig.serve(), Served::default(), "not at once");
    rig.now = rig.leases.deadline().expect("it is looked for again");
    assert!(rig.serve().freed);
    assert_eq!(rig.leases.deadline(), None);
    rig.roundtrip();
    assert_eq!(rig.client.lease_answers(lease), [GRANTED, FINISHED]);
    assert_eq!(rig.offered(), ["DP-4"]);
}

/// The kernel gives the id of a closed lease to the next one, before the session knows that
/// the first is over: ending the first does not end the second.
#[test]
fn a_lease_with_the_kernels_id_of_a_closed_one_outlives_it() {
    let listed = ["DP-2".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        ..DEFAULTS
    };
    let mut rig = Rig::new(vec![hdmi(), dp2(), headset()], rules);
    let first = rig.ask(&[0]);
    drop(rig.client.take_lease_fd(first));
    let second = rig.ask(&[1]);
    assert_eq!(rig.client.lease_answers(second), [GRANTED]);
    assert_eq!(rig.kms.leased_crtcs().len(), 2, "each has its own");

    rig.leases.device_changed();
    assert!(rig.serve().freed);
    rig.roundtrip();
    assert_eq!(rig.client.lease_answers(first), [GRANTED, FINISHED]);
    assert_eq!(rig.client.lease_answers(second), [GRANTED]);
    let living = rig.kms.living_leases().expect("the leases are listed");
    assert_eq!(living, [LeaseNumber(2)].into());
}

/// A client sees neither the desktop's HDR on the connector it gets, nor does the next one
/// see what it set.
#[test]
fn a_connector_is_leased_without_the_colors_shown_on_it_before() {
    let listed = ["DP-2".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        ..DEFAULTS
    };
    let mut rig = Rig::new(vec![hdmi(), dp2()], rules);
    let colors = |kms: &FakeKms| {
        let shown = kms.snapshot();
        let dp2 = &shown.connectors[&DP2].properties;
        (dp2.value("Colorspace"), dp2.value("HDR_OUTPUT_METADATA"))
    };
    let hdr = ConnectorColorState {
        colorspace: Colorspace::Bt2020Rgb,
        hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(1000.0, 400.0, 0.005)),
        max_bpc: 10,
    };
    rig.kms.apply_to(DP2, &hdr).expect("HDR is written");
    assert_ne!(colors(&rig.kms), (0, 0));

    let lease = rig.ask(&[0]);
    assert_eq!(rig.client.lease_answers(lease), [GRANTED]);
    assert_eq!(colors(&rig.kms), (0, 0));

    rig.kms.lessee_lights();
    assert_ne!(colors(&rig.kms), (0, 0));
    rig.client.destroy_lease(lease);
    rig.roundtrip();
    assert!(rig.serve().freed);
    assert_eq!(colors(&rig.kms), (0, 0));
}

/// Nothing is asked for ever: a deadline that passed and that nothing settles would wake the
/// session without end.
#[test]
fn no_deadline_outlives_the_clients_and_the_headset() {
    let mut rig = Rig::with_headset();
    let lease = rig.ask(&[0]);
    let mut late = rig.fixture.connect().expect("a client");
    rig.fixture.roundtrip(&mut late).expect("a roundtrip");
    rig.kms.refuse_looks(true);
    rig.leases.device_changed();
    rig.serve();
    let again = rig.leases.deadline().expect("both are tried again");

    rig.leases
        .connectors_read(vec![hdmi(), dp2(), unplugged(headset())], DEFAULTS);
    drop(late);
    rig.roundtrip();
    rig.serve();
    rig.roundtrip();
    assert_eq!(rig.client.lease_answers(lease), [GRANTED, FINISHED]);

    rig.now = again;
    // As the session does: it serves nothing that is idle.
    for _ in 0..2 {
        if !rig.leases.is_idle(rig.fixture.state_mut()) {
            rig.serve();
        }
        let now = rig.now;
        rig.leases.remove_due_globals(rig.fixture.state(), now);
        match rig.leases.deadline() {
            Some(due) => {
                assert!(due > rig.now, "a deadline that passed is still armed");
                rig.now = due;
            }
            None => break,
        }
    }
    assert!(rig.leases.is_idle(rig.fixture.state_mut()));
    let now = rig.now;
    rig.leases.remove_due_globals(rig.fixture.state(), now);
    assert_eq!(rig.leases.deadline(), None);
}

#[test]
fn a_client_the_device_cannot_be_opened_for_is_greeted_later() {
    const CANNOT: &str =
        "the KMS device cannot be opened for a client that may lease; trying again";
    let mut rig = Rig::with_headset();
    let mut late = rig.fixture.connect().expect("a client");
    rig.fixture.roundtrip(&mut late).expect("a roundtrip");
    rig.kms.refuse_looks(true);
    let ((), log) = capture(|| {
        rig.serve();
        rig.serve();
        rig.now = rig.leases.deadline().expect("it is tried again");
        rig.serve();
    });
    assert_eq!(log.lines(CANNOT).len(), 1, "it is told once");
    rig.kms.refuse_looks(false);
    rig.now = rig.leases.deadline().expect("it is tried again");
    rig.serve();
    assert_eq!(rig.leases.deadline(), None);
    rig.fixture.roundtrip(&mut late).expect("a roundtrip");
    assert_eq!(late.take_lease_told().len(), 3, "fd, connector, done");
}

#[test]
fn a_lease_ends_as_its_connector_is_unplugged_changes_its_monitor_or_becomes_the_desktops() {
    let another = {
        let mut facts = headset();
        facts.identity.model = "Another".into();
        facts
    };
    let claimed = LeaseRules {
        claimed: &|_| true,
        ..DEFAULTS
    };
    for (what, read, rules) in [
        ("unplugged", unplugged(headset()), DEFAULTS),
        ("another monitor", another, DEFAULTS),
        ("the desktop's", headset(), claimed),
    ] {
        let mut rig = Rig::with_headset();
        let lease = rig.ask(&[0]);
        rig.leases.connectors_read(vec![hdmi(), dp2(), read], rules);
        assert!(rig.serve().freed, "{what}");
        rig.roundtrip();
        assert_eq!(
            rig.client.lease_answers(lease),
            [GRANTED, FINISHED],
            "{what}"
        );
        assert!(rig.kms.leased_crtcs().is_empty(), "{what}");
    }
}

/// While another VT is shown nothing is leased or on offer; the lease is revoked before the
/// device is activated, as its lessee could go on then.
#[test]
fn a_pause_ends_the_leases_and_the_activation_revokes_them() {
    let mut rig = Rig::with_headset();
    let lease = rig.ask(&[0]);
    rig.kms.lessee_lights();
    rig.client.take_lease_told();
    rig.journal.take();

    rig.kms.pause();
    rig.serve_while(false);
    rig.roundtrip();
    assert_eq!(rig.client.lease_answers(lease), [GRANTED, FINISHED]);
    assert!(rig.journal.take().contains(&ended(1, true)));
    assert_eq!(
        rig.kms.leased_crtcs(),
        [CRTCS[1]].into(),
        "still the lessee's"
    );
    let mut late = rig.fixture.connect().expect("a client");
    rig.fixture.roundtrip(&mut late).expect("a roundtrip");
    rig.now = at(9000);
    rig.serve_while(false);
    rig.fixture.roundtrip(&mut late).expect("a roundtrip");
    assert!(late.global_version(GLOBAL).is_some());
    assert_eq!(
        late.take_lease_told(),
        [],
        "no fd of a device without a master"
    );
    assert_eq!(rig.journal.take(), [], "nor is KMS asked again");
    assert_eq!(rig.leases.deadline(), None);

    rig.kms.activate(&[]).expect("the device is activated");
    assert_eq!(rig.journal.take(), [TtyEntry::KmsActivate, revoked(1)]);
    assert!(rig.serve().freed);
    assert_eq!(rig.journal.take(), [ended(1, false)]);
    assert!(rig.kms.lit_by_lessees().is_empty());
    rig.fixture.roundtrip(&mut late).expect("a roundtrip");
    assert_eq!(late.take_lease_told().len(), 3, "fd, connector, done");
}

/// The seat has not made the session the DRM master again as it activates the device: the
/// reset that retries it revokes the lease, which is over then as after any activation.
#[test]
fn a_lease_is_revoked_by_the_activation_that_succeeds() {
    let mut rig = Rig::with_headset();
    rig.ask(&[0]);
    // As logind and the session do it.
    rig.kms.lose_master();
    rig.serve_while(false);
    rig.kms.pause();
    rig.journal.take();

    rig.kms.fail_next_activations(1);
    rig.kms.activate(&[]).expect_err("not the DRM master yet");
    assert_eq!(rig.serve_while(false), Served::default());
    rig.kms.reset(&[]).expect("the device is activated");
    assert!(rig.serve().freed);
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::KmsActivate,
            TtyEntry::KmsReset,
            revoked(1),
            ended(1, false)
        ]
    );
    assert_eq!(rig.offered(), ["DP-4"]);
    rig.roundtrip();
    assert_eq!(rig.client.lease_offers(), 2, "offered anew");
}

#[test]
fn a_lease_kms_cannot_end_stays_leased_out_and_is_ended_later() {
    let mut rig = Rig::with_headset();
    let lease = rig.ask(&[0]);
    rig.client.destroy_lease(lease);
    rig.roundtrip();
    rig.kms.refuse_next_end_of_lease(Errno::BUSY);
    let (served, log) = capture(|| rig.serve());
    assert_eq!(served, Served::default());
    assert!(said(&log, "the DRM lease cannot be ended; trying again"));
    assert_eq!(rig.kms.leased_crtcs().len(), 1);
    assert!(rig.offered().is_empty(), "nor is its connector on offer");
    let living = rig.kms.living_leases().expect("the leases are listed");
    assert!(living.is_empty(), "revoked, and not cleared yet");

    let due = rig.now.checked_add(ASK_AGAIN).expect("a time");
    assert_eq!(rig.leases.deadline(), Some(due));
    rig.now = due;
    assert!(rig.serve().freed);
    assert_eq!(rig.leases.deadline(), None);
    assert_eq!(rig.offered(), ["DP-4"]);
}

/// A connector listed while it is a head of the desktop, driven or not, is set aside at once,
/// and on offer once the head went: until then a client would find a device without any.
#[test]
fn a_connector_is_on_offer_once_it_is_no_head() {
    let mut rig = Rig::new(vec![hdmi(), dp2()], DEFAULTS);
    rig.heads.push((DP2, Some(CRTCS[1])));
    let listed = ["DP-2".to_owned()];
    let rules = LeaseRules {
        listed: &listed,
        ..DEFAULTS
    };
    let left = rig.leases.rules_read(rules).expect("another split");
    assert_eq!(left, [hdmi()]);
    assert!(rig.leases.rules_read(rules).is_none(), "the same split");
    rig.serve();
    assert!(!rig.is_listed());
    rig.heads[1].1 = None;
    rig.serve();
    assert!(!rig.is_listed(), "turned off, and still a head");
    rig.heads.pop();
    rig.serve();
    assert_eq!(rig.offered(), ["DP-2"]);

    let left = rig.leases.rules_read(DEFAULTS).expect("another split");
    assert_eq!(left, [hdmi(), dp2()]);
    rig.serve();
    assert!(!rig.is_listed());
}

#[test]
fn the_end_of_the_session_ends_every_lease() {
    let mut rig = Rig::with_headset();
    rig.ask(&[0]);
    rig.kms.lessee_lights();
    rig.journal.take();
    let now = rig.now;
    rig.kms.refuse_next_end_of_lease(Errno::BUSY);
    rig.leases.end_all(&mut rig.kms, now);
    assert_eq!(rig.journal.take(), [ended(1, true), ended(1, false)]);
    assert!(rig.kms.lit_by_lessees().is_empty());
}

/// The device's side alone: what is leased is not leased again, and the desktop's TESTs
/// neither see nor write it.
#[test]
fn the_device_leaves_what_it_leased_out_of_its_snapshot() {
    let mut rig = Rig::with_headset();
    let head = LeaseHead {
        connector: DP4,
        crtc: CRTCS[2],
    };
    let lease = rig.kms.lease(&[head]).expect("a lease");
    rig.kms.lessee_lights();
    assert!(rig.kms.lease(&[head]).is_err(), "EBUSY");
    let seen = DeviceTestKms::snapshot(&rig.kms).expect("a snapshot");
    for object in lease.heads.iter().flat_map(|head| head.objects()) {
        assert!(
            !seen.connectors.contains_key(&object)
                && !seen.crtcs.contains_key(&object)
                && !seen.planes.contains_key(&object),
            "{object}"
        );
    }
    rig.kms.end_lease(lease.number).expect("it ends");
    rig.kms.end_lease(lease.number).expect("once more is fine");
    assert!(rig.kms.lease(&[head]).is_ok(), "it is free again");
}

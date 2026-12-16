// SPDX-License-Identifier: GPL-3.0-or-later
//! ADR-029 decision 15 (CP-M5b-0's D-16, J-2363; m5b-tables 2.7): each client may hold 4096
//! image-description objects (ready or failed, however made) and 4096 unfinished creators
//! (64 until Firefox 160 left more: judgment-log 137); the request beyond either ends it with
//! `wl_display.error(no_memory)`, and its objects go with it. A creator's place is given back
//! by its `create` (its destructor; the interface has no destroy) or its client's going. A
//! client is warned once as its unfinished creators reach 64, and the ones it leaves are told
//! at DEBUG as it goes. The whole ledger holds 65536 records: a description beyond it fails
//! `operating_system` (m5b-tables 2.3) until records go.

use koke_resource::census::CensusSnapshot;
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::Cause;

use super::{bound, creator, described, error_of, failed_cause, gamma22, pq, ready_identity};
use crate::app::census_keys::{
    COLOR_CREATORS, COLOR_IMAGE_DESCRIPTION_OBJECTS, COLOR_IMAGE_DESCRIPTIONS,
};
use crate::app::color::{ColorState, Limits};
use crate::testkit::client::{ParamsRequest, ShmContents};
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::{CapturedLog, LoggedEvent, capture};

const NO_MEMORY: (&str, u32) = ("wl_display", 2);

/// The color counts of `snapshot`: records, objects, creators.
fn counts(snapshot: &CensusSnapshot) -> [u64; 3] {
    [
        COLOR_IMAGE_DESCRIPTIONS,
        COLOR_IMAGE_DESCRIPTION_OBJECTS,
        COLOR_CREATORS,
    ]
    .map(|key| snapshot.count(key))
}

/// A fixture whose ledger and budgets are `limits`.
fn limited(limits: Limits) -> Fixture {
    let mut fixture = Fixture::new().expect("a fixture");
    let census = fixture.state().census().clone();
    fixture.state_mut().color = ColorState::with_limits(&census, limits);
    fixture
}

/// The budgets of ADR-029 decision 15.
#[test]
fn the_budgets_are_the_decisions() {
    assert_eq!(
        Limits::DEFAULT,
        Limits {
            records: 65536,
            objects: 4096,
            creators: 4096,
        }
    );
}

/// The budget's creators that never `create` are held; the one past it ends the client with
/// `no_memory`, and the census is back where it was.
#[test]
fn creators_beyond_the_budget_end_the_client_with_no_memory() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let (mut client, manager) = bound(&mut fixture, 2);
    let budget = Limits::DEFAULT.creators;
    let mut made = 0;
    while made < budget {
        let chunk = (budget - made).min(256);
        for _ in 0..chunk {
            client.create_params(manager).expect("a creator");
        }
        fixture.roundtrip(&mut client).expect("within the budget");
        made += chunk;
        assert_eq!(
            fixture.census().count(COLOR_CREATORS),
            u64::try_from(made).expect("a count")
        );
    }
    client.create_params(manager).expect("a creator");
    let (interface, code) = error_of(fixture.roundtrip(&mut client));
    assert_eq!((interface.as_str(), code), NO_MEMORY);
    fixture.settle(&mut []).expect("the client goes");
    assert_eq!(counts(&fixture.census()), counts(&base));
}

/// J-10282 (judgment-log 137): a client may leave more than 64 creators unfinished (Firefox
/// 160 does, and was ended at the 65th): they are held, and counted.
#[test]
fn a_client_may_hold_more_than_64_unfinished_creators() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census().count(COLOR_CREATORS);
    let (mut client, manager) = bound(&mut fixture, 1);
    for _ in 0..65 {
        client.create_params(manager).expect("a creator");
    }
    fixture.roundtrip(&mut client).expect("65 are held");
    assert_eq!(fixture.census().count(COLOR_CREATORS), base + 65);
}

/// What the WARN of many unfinished creators says.
const MANY_CREATORS: &str = "color: a client holds many unfinished image description creators; \
                             only their create or the client's going gives them back";

/// The one event of `log` at WARN or above.
fn the_warning(log: &CapturedLog) -> &LoggedEvent {
    let warnings = log.at_or_above(tracing::Level::WARN);
    assert_eq!(warnings.len(), 1, "{log:?}");
    warnings[0]
}

/// J-10283: a client is warned once, as its unfinished creators reach 64, by its client id
/// and pid with the counts; neither the 63rd nor the 65th says anything, and another client
/// is warned of its own.
#[test]
fn a_client_is_warned_once_as_its_unfinished_creators_reach_64() {
    let mut fixture = Fixture::new().expect("a fixture");
    let pid = std::process::id().to_string();
    let budget = Limits::DEFAULT.creators.to_string();
    let mut warned = Vec::new();
    for _ in 0..2 {
        let (mut client, manager) = bound(&mut fixture, 2);
        for _ in 0..63 {
            client.create_params(manager).expect("a creator");
        }
        let ((), log) = capture(|| fixture.roundtrip(&mut client).expect("63 are held"));
        assert!(log.at_or_above(tracing::Level::WARN).is_empty(), "{log:?}");

        client.create_params(manager).expect("the 64th");
        let ((), log) = capture(|| fixture.roundtrip(&mut client).expect("64 are held"));
        let warning = the_warning(&log);
        assert_eq!(warning.message, MANY_CREATORS);
        for (name, value) in [
            ("pid", pid.as_str()),
            ("creators", "64"),
            ("budget", budget.as_str()),
        ] {
            assert_eq!(warning.field(name), Some(value), "{name}: {warning:?}");
        }
        warned.push(warning.field("client").expect("the client id").to_owned());

        client.create_params(manager).expect("the 65th");
        let ((), log) = capture(|| fixture.roundtrip(&mut client).expect("65 are held"));
        assert!(log.at_or_above(tracing::Level::WARN).is_empty(), "{log:?}");
        fixture.disconnect(client).expect("the client goes");
    }
    assert_ne!(warned[0], warned[1], "each client is warned of its own");
}

/// What the DEBUG line of a client's unfinished creators says.
const LEFT_UNFINISHED: &str = "color: a client went with unfinished image description creators";

/// J-10285: a client that goes with creators it never `create`d is told once at DEBUG, by
/// how many there were of each set (nothing, the transfer function only, the primaries only,
/// both, any with luminances); a creator that made its description is not one of them, and a
/// client whose creators all did is told nothing. The line names the client's process by the
/// pid its socket had as its budget was made (J-10302): it is gone as the line is written.
#[test]
fn a_client_that_goes_tells_the_creators_it_left_unfinished_at_debug() {
    let mut fixture = Fixture::new().expect("a fixture");
    let pid = std::process::id().to_string();
    let (mut client, manager) = bound(&mut fixture, 2);
    let [tf, primaries] = gamma22();
    let luminances = ParamsRequest::Luminances([2000, 80, 80]);
    let sets: [&[ParamsRequest]; 7] = [
        &[],
        &[],
        &[tf],
        &[primaries],
        &[tf, primaries],
        &[tf, primaries, luminances],
        &[luminances],
    ];
    for set in sets {
        creator(&mut client, manager, set);
    }
    described(&mut client, manager, &gamma22());
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let ((), log) = capture(|| fixture.disconnect(client).expect("the client goes"));
    let told = log.lines(LEFT_UNFINISHED);
    assert_eq!(told.len(), 1, "{log:?}");
    assert_eq!(told[0].level, tracing::Level::DEBUG);
    for (name, value) in [
        ("pid", pid.as_str()),
        ("creators", "7"),
        ("nothing", "2"),
        ("tf_only", "1"),
        ("primaries_only", "1"),
        ("both", "1"),
        ("with_luminances", "2"),
    ] {
        assert_eq!(told[0].field(name), Some(value), "{name}: {:?}", told[0]);
    }
    assert!(told[0].field("client").is_some(), "{:?}", told[0]);

    let (mut tidy, manager) = bound(&mut fixture, 2);
    described(&mut tidy, manager, &gamma22());
    fixture.roundtrip(&mut tidy).expect("a roundtrip");
    let ((), log) = capture(|| fixture.disconnect(tidy).expect("the client goes"));
    assert!(log.lines(LEFT_UNFINISHED).is_empty(), "{log:?}");
}

/// J-10281: a creator's `create` (its destructor: the interface has no destroy) gives its
/// place back as the request returns. A lone creator's leaves the census where it was; with
/// the budget of two full, a third creator fits once one of the two has made its description.
#[test]
fn a_creators_create_gives_its_place_back() {
    let mut fixture = limited(Limits {
        creators: 2,
        ..Limits::DEFAULT
    });
    let base = fixture.census().count(COLOR_CREATORS);
    let (mut client, manager) = bound(&mut fixture, 2);
    let lone = creator(&mut client, manager, &gamma22());
    fixture.roundtrip(&mut client).expect("a creator");
    assert_eq!(fixture.census().count(COLOR_CREATORS), base + 1);
    let description = client.create_from_params(lone).expect("a create");
    fixture.roundtrip(&mut client).expect("a create");
    assert!(ready_identity(&client, description).is_some());
    assert_eq!(fixture.census().count(COLOR_CREATORS), base);

    let first = creator(&mut client, manager, &gamma22());
    client.create_params(manager).expect("a creator");
    fixture.roundtrip(&mut client).expect("two are fine");
    assert_eq!(fixture.census().count(COLOR_CREATORS), base + 2);
    let description = client.create_from_params(first).expect("a create");
    fixture.roundtrip(&mut client).expect("a create");
    assert!(ready_identity(&client, description).is_some());
    assert_eq!(fixture.census().count(COLOR_CREATORS), base + 1);
    client.create_params(manager).expect("a creator");
    fixture
        .roundtrip(&mut client)
        .expect("the place was given back");
    assert_eq!(fixture.census().count(COLOR_CREATORS), base + 2);
}

/// J-10281: one client that makes more creators than the budget holds, each finished by its
/// `create` (and the description destroyed, within the objects' budget), goes on, and leaves
/// the census where it was.
#[test]
fn create_cycles_beyond_the_budget_keep_the_client() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let (mut client, manager) = bound(&mut fixture, 2);
    let cycles = Limits::DEFAULT.creators + 1;
    let mut made = 0;
    while made < cycles {
        let chunk = (cycles - made).min(256);
        for _ in 0..chunk {
            let description = described(&mut client, manager, &gamma22());
            client
                .destroy_image_description(description)
                .expect("a destroy");
        }
        fixture.roundtrip(&mut client).expect("the client goes on");
        made += chunk;
    }
    assert_eq!(counts(&fixture.census()), counts(&base));
}

/// 4096 ready descriptions are held; the 4097th ends the client with `no_memory`.
#[test]
fn descriptions_beyond_the_budget_end_the_client_with_no_memory() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let (mut client, manager) = bound(&mut fixture, 2);
    for chunk in 0..16 {
        for _ in 0..256 {
            client.create_windows_scrgb(manager).expect("a request");
        }
        fixture.roundtrip(&mut client).expect("within the budget");
        assert_eq!(
            fixture.census().count(COLOR_IMAGE_DESCRIPTION_OBJECTS),
            256 * (chunk + 1)
        );
    }
    client.create_windows_scrgb(manager).expect("a request");
    let (interface, code) = error_of(fixture.roundtrip(&mut client));
    assert_eq!((interface.as_str(), code), NO_MEMORY);
    fixture.settle(&mut []).expect("the client goes");
    assert_eq!(counts(&fixture.census()), counts(&base));
}

/// Failed descriptions count too (D-16: failing does not make room), and so do the preferred
/// ones: past the budget, `no_memory`.
#[test]
fn failed_and_preferred_descriptions_count_against_the_budget() {
    for preferred in [false, true] {
        let mut fixture = limited(Limits {
            objects: 8,
            ..Limits::DEFAULT
        });
        let base = fixture.census();
        let (mut client, manager) = bound(&mut fixture, 3);
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        let feedback = client
            .get_color_feedback(manager, toplevel)
            .expect("a feedback");
        let make = |client: &mut crate::testkit::client::TestClient| {
            if preferred {
                client.get_preferred(feedback, false).expect("a request")
            } else {
                described(
                    client,
                    manager,
                    &[
                        ParamsRequest::TfNamed(2),
                        ParamsRequest::Primaries([0, 0, 0, 0, 0, 0, 312_700, 329_000]),
                    ],
                )
            }
        };
        let held: Vec<_> = (0..8).map(|_| make(&mut client)).collect();
        fixture.roundtrip(&mut client).expect("within the budget");
        for description in held {
            if preferred {
                assert!(ready_identity(&client, description).is_some());
            } else {
                assert_eq!(
                    failed_cause(&client, description),
                    Some(Cause::Unsupported.into())
                );
            }
        }
        make(&mut client);
        let (interface, code) = error_of(fixture.roundtrip(&mut client));
        assert_eq!(
            (interface.as_str(), code),
            NO_MEMORY,
            "preferred {preferred}"
        );
        fixture.settle(&mut []).expect("the client goes");
        assert_eq!(
            counts(&fixture.census()),
            counts(&base),
            "preferred {preferred}"
        );
    }
}

/// m5b-tables 2.3: past the ledger's records, a new set fails `operating_system` (one that
/// is already a record is still ready), until a record goes.
#[test]
fn a_full_ledger_fails_operating_system_until_records_go() {
    let mut fixture = limited(Limits {
        // The output description kokeWM holds, and two of the client's.
        records: 3,
        ..Limits::DEFAULT
    });
    let (mut client, manager) = bound(&mut fixture, 2);
    let first = described(&mut client, manager, &gamma22());
    let second = described(&mut client, manager, &pq());
    let refused = client.create_windows_scrgb(manager).expect("a request");
    let again = described(&mut client, manager, &gamma22());
    fixture.roundtrip(&mut client).expect("the client goes on");
    assert!(ready_identity(&client, first).is_some());
    assert!(ready_identity(&client, second).is_some());
    assert_eq!(
        failed_cause(&client, refused),
        Some(Cause::OperatingSystem.into())
    );
    assert_eq!(
        ready_identity(&client, again),
        ready_identity(&client, first),
        "an existing record takes no room"
    );

    client.destroy_image_description(second).expect("a destroy");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let room = client.create_windows_scrgb(manager).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(ready_identity(&client, room).is_some(), "a record went");
}

/// m5b-tables 2.7: a client that goes leaves no creator, object or record behind, though it
/// had a creator unfinished, descriptions, a surface's description committed and a
/// feedback.
#[test]
fn a_disconnected_client_leaves_no_color_objects_or_records() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let (mut client, manager) = bound(&mut fixture, 3);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    client.create_params(manager).expect("a creator");
    let description = described(&mut client, manager, &pq());
    client.create_windows_bt2100(manager).expect("a request");
    let surface = client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    client
        .set_surface_description(surface, description, 0)
        .expect("a set");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a commit");
    let feedback = client
        .get_color_feedback(manager, toplevel)
        .expect("a feedback");
    client.get_preferred(feedback, true).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_ne!(counts(&fixture.census()), counts(&base));
    fixture.disconnect(client).expect("the client goes");
    assert_eq!(counts(&fixture.census()), counts(&base));
}

/// C7-4 (judgment-log 145, the user's Q3, revising J-10292 (a)): the WARN of 64 unfinished
/// creators is once per connection: a client warned once that makes all their descriptions
/// and destroys them (it holds no color object then: its budget goes, the census is back
/// where it was) and holds 64 unfinished creators again is not warned again.
#[test]
fn a_client_is_warned_of_64_unfinished_creators_once_per_connection() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let held = |fixture: &Fixture| {
        let census = fixture.census();
        [COLOR_IMAGE_DESCRIPTION_OBJECTS, COLOR_CREATORS].map(|key| census.count(key))
    };
    let before = held(&fixture);

    let ((), log) = capture(|| {
        let creators: Vec<_> = (0..64)
            .map(|_| creator(&mut client, manager, &gamma22()))
            .collect();
        fixture.roundtrip(&mut client).expect("64 are held");
        for creator in creators {
            let description = client.create_from_params(creator).expect("a create");
            client
                .destroy_image_description(description)
                .expect("a destroy");
        }
        fixture.roundtrip(&mut client).expect("none is held");
        assert_eq!(held(&fixture), before, "the premise: its budget went");
        for _ in 0..64 {
            client.create_params(manager).expect("a creator");
        }
        fixture.roundtrip(&mut client).expect("64 again");
    });

    let warnings = log.lines(MANY_CREATORS);
    assert_eq!(warnings.len(), 1, "{log:?}");
}

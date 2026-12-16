// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan Q2: the creators (params, windows_scrgb, windows_bt2100), the descriptions they
//! make and the identities those are ready with (m5b-tables 1.5), and the parametric
//! creator's protocol errors and `failed(unsupported)` (m5b-tables 2.2, 2.3, 2.4).

use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::Cause;

use super::{
    bound, creator, described, error_of, failed_cause, gamma22, named, pq, ready_identity,
};
use crate::testkit::client::{ImageDescriptionEvent, ParamsRequest};
use crate::testkit::fixture::Fixture;

const PARAMS: &str = "wp_image_description_creator_params_v1";
const INCOMPLETE_SET: u32 = 0;
const ALREADY_SET: u32 = 1;
const UNSUPPORTED_FEATURE: u32 = 2;
const INVALID_TF: u32 = 3;
const INVALID_PRIMARIES_NAMED: u32 = 4;
const INVALID_LUMINANCE: u32 = 5;

/// BT.709's xy, × 1M (CM's `set_primaries`).
const BT709_XY: [i32; 8] = [
    640_000, 330_000, 300_000, 600_000, 150_000, 60_000, 312_700, 329_000,
];

/// The protocol error the requests of a creator of a manager bound at `version` end the
/// client with: `requests`, then `create` if `create`.
fn creator_error(version: u32, requests: &[ParamsRequest], create: bool) -> (String, u32) {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, version);
    let creator = creator(&mut client, manager, requests);
    if create {
        client.create_from_params(creator).expect("a create");
    }
    error_of(fixture.roundtrip(&mut client))
}

/// Whether `requests` and `create` on a manager bound at `version` make a ready description.
fn is_ready(version: u32, requests: &[ParamsRequest]) -> bool {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, version);
    let description = described(&mut client, manager, requests);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    ready_identity(&client, description).is_some()
}

/// m5b-tables 1.3 and 1.5: a version-1 description is `ready` with a 32-bit identity, a
/// later version's `ready2` with a 64-bit one; neither is 0 (CM:1527).
#[test]
fn a_parametric_description_is_ready_with_its_versions_identity_event() {
    for version in 1..=3 {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, version);
        let description = described(&mut client, manager, &gamma22());
        fixture.roundtrip(&mut client).expect("a roundtrip");
        match client.image_description_events(description) {
            [ImageDescriptionEvent::Ready(id)] if version == 1 => assert_ne!(*id, 0),
            [ImageDescriptionEvent::Ready2(id)] if version > 1 => assert_ne!(*id, 0),
            other => panic!("v{version}: {other:?}"),
        }
    }
}

/// CM:518-519, :625-626: the Windows descriptions are ready (BT.2100 from version 3).
#[test]
fn the_windows_descriptions_are_ready() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 3);
    let scrgb = client.create_windows_scrgb(manager).expect("a request");
    let bt2100 = client.create_windows_bt2100(manager).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (scrgb, bt2100) = (
        ready_identity(&client, scrgb).expect("scRGB is ready"),
        ready_identity(&client, bt2100).expect("BT.2100 is ready"),
    );
    assert_ne!(scrgb, bt2100);
    let (mut v1, manager) = bound(&mut fixture, 1);
    let narrow = v1.create_windows_scrgb(manager).expect("a request");
    fixture.roundtrip(&mut v1).expect("a roundtrip");
    assert!(matches!(
        v1.image_description_events(narrow),
        [ImageDescriptionEvent::Ready(id)] if *id != 0
    ));
}

/// m5b-plan 4.3, m5b-tables 1.5: equal sets share one record while it lives, across
/// clients; once it is gone its identity is never used again (CM:1533), and different sets
/// never share one (CM:1523-1525).
#[test]
fn equal_sets_share_one_identity_while_it_lives_and_never_again() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut a, manager_a) = bound(&mut fixture, 2);
    let (mut b, manager_b) = bound(&mut fixture, 3);
    let first = described(&mut a, manager_a, &gamma22());
    let second = described(&mut b, manager_b, &gamma22());
    let other = described(&mut a, manager_a, &pq());
    fixture.roundtrip(&mut a).expect("a roundtrip");
    fixture.roundtrip(&mut b).expect("a roundtrip");
    let id = ready_identity(&a, first).expect("ready");
    assert_eq!(ready_identity(&b, second), Some(id), "the same record");
    assert_ne!(ready_identity(&a, other), Some(id), "another record");

    a.destroy_image_description(first).expect("a destroy");
    fixture.roundtrip(&mut a).expect("a roundtrip");
    let third = described(&mut a, manager_a, &gamma22());
    fixture.roundtrip(&mut a).expect("a roundtrip");
    assert_eq!(
        ready_identity(&a, third),
        Some(id),
        "b's object keeps it alive"
    );

    a.destroy_image_description(third).expect("a destroy");
    b.destroy_image_description(second).expect("a destroy");
    fixture.roundtrip(&mut a).expect("a roundtrip");
    fixture.roundtrip(&mut b).expect("a roundtrip");
    let again = described(&mut a, manager_a, &gamma22());
    fixture.roundtrip(&mut a).expect("a roundtrip");
    let new_id = ready_identity(&a, again).expect("ready");
    assert_ne!(new_id, id, "a gone record's identity is not used again");
}

/// m5b-tables 2.2 (CM:1093-1095): `create` without a transfer function or without primaries
/// is `incomplete_set`.
#[test]
fn a_set_without_tf_or_primaries_is_incomplete_set() {
    let [tf, primaries] = gamma22();
    for requests in [vec![tf], vec![primaries], vec![]] {
        assert_eq!(
            creator_error(2, &requests, true),
            (PARAMS.to_owned(), INCOMPLETE_SET),
            "{requests:?}"
        );
    }
}

/// m5b-tables 2.2: setting a property twice is `already_set`; the two requests of the
/// primaries (named and xy) set one property, so do those of the transfer function.
#[test]
fn setting_a_property_twice_is_already_set() {
    let [tf, primaries] = gamma22();
    let cases = [
        vec![tf, tf],
        vec![primaries, ParamsRequest::Primaries(BT709_XY)],
        vec![ParamsRequest::Primaries(BT709_XY), primaries],
        vec![
            ParamsRequest::Luminances([2000, 80, 80]),
            ParamsRequest::Luminances([2000, 80, 80]),
        ],
        vec![
            ParamsRequest::MasteringPrimaries(BT709_XY),
            ParamsRequest::MasteringPrimaries(BT709_XY),
        ],
        vec![
            ParamsRequest::MasteringLuminance([50, 1000]),
            ParamsRequest::MasteringLuminance([50, 1000]),
        ],
    ];
    for requests in cases {
        assert_eq!(
            creator_error(1, &requests, false),
            (PARAMS.to_owned(), ALREADY_SET),
            "{requests:?}"
        );
    }
}

/// m5b-tables 2.4 #2 (J-2275): `set_max_cll` and `set_max_fall` again take the later value,
/// with no error (the XML gives them no `already_set`).
#[test]
fn max_cll_and_max_fall_set_twice_take_the_later() {
    let requests = [
        gamma22().as_slice(),
        &[
            ParamsRequest::MaxCll(300),
            ParamsRequest::MaxCll(400),
            ParamsRequest::MaxFall(100),
            ParamsRequest::MaxFall(200),
        ],
    ]
    .concat();
    assert!(is_ready(2, &requests));
}

/// m5b-tables 2.2: kokeWM offers no `set_tf_power`, so it is `unsupported_feature`, before
/// its exponent is looked at.
#[test]
fn set_tf_power_is_an_unsupported_feature() {
    for eexp in [22_000, 0] {
        assert_eq!(
            creator_error(1, &[ParamsRequest::TfPower(eexp)], false),
            (PARAMS.to_owned(), UNSUPPORTED_FEATURE),
            "{eexp}"
        );
    }
}

/// m5b-tables 2.2 (CM:1135-1136): a transfer function the bound version was not offered,
/// or a number that names none, is `invalid_tf`; version 1's srgb is fine.
#[test]
fn a_tf_its_version_was_not_offered_is_invalid_tf() {
    let tf = |tf: TransferFunction| ParamsRequest::TfNamed(tf.into());
    let cases = [
        (1, tf(TransferFunction::CompoundPower24)),
        (2, tf(TransferFunction::Srgb)),
        (3, tf(TransferFunction::Srgb)),
        (1, tf(TransferFunction::Hlg)),
        (3, tf(TransferFunction::Gamma28)),
        (2, ParamsRequest::TfNamed(99)),
    ];
    for (version, request) in cases {
        assert_eq!(
            creator_error(version, &[request], false),
            (PARAMS.to_owned(), INVALID_TF),
            "v{version} {request:?}"
        );
    }
    assert!(is_ready(1, &named(TransferFunction::Srgb, Primaries::Srgb)));
    assert!(is_ready(
        2,
        &named(TransferFunction::CompoundPower24, Primaries::Srgb)
    ));
}

/// m5b-tables 2.2 (CM:1177-1179): primaries not offered, or a number that names none, are
/// `invalid_primaries_named`.
#[test]
fn primaries_not_offered_are_invalid_primaries_named() {
    for request in [
        ParamsRequest::PrimariesNamed(Primaries::Pal.into()),
        ParamsRequest::PrimariesNamed(Primaries::AdobeRgb.into()),
        ParamsRequest::PrimariesNamed(99),
    ] {
        assert_eq!(
            creator_error(3, &[request], false),
            (PARAMS.to_owned(), INVALID_PRIMARIES_NAMED),
            "{request:?}"
        );
    }
}

/// m5b-tables 2.2 and 2.4 #1 (J-2274): a reference white not above the minimum is
/// `invalid_luminance` as `set_luminances` comes.
#[test]
fn a_reference_white_not_above_the_minimum_is_invalid_luminance_at_once() {
    for luminances in [[10_000, 80, 1], [2_000, 80, 0]] {
        assert_eq!(
            creator_error(2, &[ParamsRequest::Luminances(luminances)], false),
            (PARAMS.to_owned(), INVALID_LUMINANCE),
            "{luminances:?}"
        );
    }
}

/// m5b-tables 2.2 and 2.4 #1 (J-2274): a maximum not above the minimum is
/// `invalid_luminance` (at `set_luminances` when the transfer function came first, I3-03;
/// at `create` when it comes after), unless the transfer function is st2084_pq, whose
/// maximum is the minimum + 10000 (CM:1233-1234).
#[test]
fn a_maximum_not_above_the_minimum_is_invalid_luminance_at_create_but_not_with_pq() {
    let luminances = ParamsRequest::Luminances([2_000, 0, 80]);
    let requests = [gamma22().as_slice(), &[luminances]].concat();
    assert_eq!(
        creator_error(2, &requests, true),
        (PARAMS.to_owned(), INVALID_LUMINANCE)
    );
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let creator = creator(&mut client, manager, &[luminances]);
    fixture
        .roundtrip(&mut client)
        .expect("no error before the transfer function is known");
    for request in pq() {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a create");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        ready_identity(&client, description).is_some(),
        "PQ ignores it"
    );
}

/// CP-M5b-2 I3-03 (m5b-tables 2.4 #1 and 5 章の 2, CM's "when the request is made"): once a
/// transfer function other than st2084_pq is set, a maximum not above the minimum is
/// `invalid_luminance` as `set_luminances` comes, not only at `create`; after st2084_pq it is
/// no error.
#[test]
fn a_maximum_not_above_the_minimum_after_a_non_pq_tf_is_invalid_luminance_at_once() {
    for (min, max) in [(2_000, 0), (10_000, 1)] {
        let luminances = ParamsRequest::Luminances([min, max, 80]);
        let requests = [gamma22().as_slice(), &[luminances]].concat();
        assert_eq!(
            creator_error(2, &requests, false),
            (PARAMS.to_owned(), INVALID_LUMINANCE),
            "{min} {max}"
        );
    }
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let requests = [
        pq().as_slice(),
        &[ParamsRequest::Luminances([2_000, 0, 80])],
    ]
    .concat();
    let _creator = creator(&mut client, manager, &requests);
    fixture
        .roundtrip(&mut client)
        .expect("st2084_pq ignores the maximum");
}

/// m5b-tables 2.2 (CM:1353-1354): a mastering maximum not above its minimum is
/// `invalid_luminance`.
#[test]
fn a_mastering_maximum_not_above_its_minimum_is_invalid_luminance() {
    for range in [[10_000, 1], [50, 0]] {
        assert_eq!(
            creator_error(1, &[ParamsRequest::MasteringLuminance(range)], false),
            (PARAMS.to_owned(), INVALID_LUMINANCE),
            "{range:?}"
        );
    }
}

/// m5b-tables 2.2 (CM:1097-1098): max_fall above max_cll is `invalid_luminance` at
/// `create`; 0 is "none" (J-2357).
#[test]
fn max_fall_above_max_cll_is_invalid_luminance() {
    let with = |cll, fall| {
        [
            pq().as_slice(),
            &[ParamsRequest::MaxCll(cll), ParamsRequest::MaxFall(fall)],
        ]
        .concat()
    };
    assert_eq!(
        creator_error(2, &with(400, 1000), true),
        (PARAMS.to_owned(), INVALID_LUMINANCE)
    );
    assert!(is_ready(2, &with(0, 1000)), "max_cll 0 is none");
    assert!(is_ready(2, &with(1000, 400)));
}

/// m5b-tables 2.2 and ADR-029 decision 16 (J-2356, J-2357): at version 1 only, max_cll and
/// max_fall must be inside the effective mastering range: the primary one when unset
/// (gamma22's default maximum is 80 cd/m²). Versions 2 and 3 take the same requests.
#[test]
fn light_levels_outside_the_mastering_range_are_invalid_luminance_at_v1_only() {
    let default_range = [gamma22().as_slice(), &[ParamsRequest::MaxCll(100)]].concat();
    let mastered = [
        pq().as_slice(),
        &[
            ParamsRequest::MasteringLuminance([50, 1000]),
            ParamsRequest::MaxCll(4000),
        ],
    ]
    .concat();
    for requests in [default_range, mastered] {
        assert_eq!(
            creator_error(1, &requests, true),
            (PARAMS.to_owned(), INVALID_LUMINANCE),
            "{requests:?}"
        );
        assert!(is_ready(2, &requests), "v2: {requests:?}");
        assert!(is_ready(3, &requests), "v3: {requests:?}");
    }
    let unknown = [gamma22().as_slice(), &[ParamsRequest::MaxCll(0)]].concat();
    assert!(is_ready(1, &unknown), "0 is none");
}

/// m5b-tables 2.3: a set that is no protocol error but that koke-color refuses (primaries
/// that are no gamut) fails `unsupported`, and the client goes on.
#[test]
fn primaries_that_are_no_gamut_fail_unsupported() {
    let degenerate = [
        640_000, 330_000, 640_000, 330_000, 640_000, 330_000, 312_700, 329_000,
    ];
    let white_outside = [
        640_000, 330_000, 300_000, 600_000, 150_000, 60_000, 900_000, 50_000,
    ];
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let descriptions = [degenerate, white_outside].map(|xy| {
        described(
            &mut client,
            manager,
            &[
                ParamsRequest::TfNamed(TransferFunction::Gamma22.into()),
                ParamsRequest::Primaries(xy),
            ],
        )
    });
    fixture.roundtrip(&mut client).expect("the client goes on");
    for description in descriptions {
        assert_eq!(
            failed_cause(&client, description),
            Some(Cause::Unsupported.into())
        );
    }
    let fine = described(
        &mut client,
        manager,
        &[
            ParamsRequest::TfNamed(TransferFunction::Gamma22.into()),
            ParamsRequest::Primaries(BT709_XY),
        ],
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(ready_identity(&client, fine).is_some());
}

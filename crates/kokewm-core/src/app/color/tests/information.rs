// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan Q2: `get_information` (m5b-tables 1.4 and 2.2): only the descriptions of an
//! output and the preferred ones allow it, and they tell their parameters once, then `done`;
//! a failed description is `not_ready`, a created one `no_information`. An output's
//! description is ready while the output is there and fails `no_output` once it is gone
//! (m5b-tables 2.3).

use koke_color::{
    ImageDescription, Luminances, MasteringLuminance, NamedPrimaries, Nits, ParametricParams,
    PrimariesParam, Tf,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::Cause;

use super::{bound, described, error_of, failed_cause, gamma22, ready_identity};
use crate::testkit::client::{InformationEvent, ParamsRequest};
use crate::testkit::fixture::Fixture;

const DESCRIPTION: &str = "wp_image_description_v1";
const NOT_READY: u32 = 0;
const NO_INFORMATION: u32 = 1;

/// BT.709's xy, × 1M.
const BT709_XY: [i32; 8] = [
    640_000, 330_000, 300_000, 600_000, 150_000, 60_000, 312_700, 329_000,
];
/// BT.2020's xy, × 1M.
const BT2020_XY: [i32; 8] = [
    708_000, 292_000, 170_000, 797_000, 131_000, 46_000, 312_700, 329_000,
];

fn nits(v: f64) -> Nits {
    Nits::new(v).expect("a luminance")
}

/// m5b-tables 2.2 (CM:1415-1417): a failed description is never ready: its
/// `get_information` is `not_ready`.
#[test]
fn get_information_of_a_failed_description_is_not_ready() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let failed = described(
        &mut client,
        manager,
        &[
            ParamsRequest::TfNamed(2),
            ParamsRequest::Primaries([0, 0, 0, 0, 0, 0, 312_700, 329_000]),
        ],
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        failed_cause(&client, failed),
        Some(Cause::Unsupported.into())
    );
    client.get_information(failed).expect("a request");
    assert_eq!(
        error_of(fixture.roundtrip(&mut client)),
        (DESCRIPTION.to_owned(), NOT_READY)
    );
}

/// m5b-tables 1.4 and 2.2 (CM:518, :625, :1118): the descriptions of the creators do not
/// allow `get_information`: `no_information`.
#[test]
fn get_information_of_a_created_description_is_no_information() {
    for which in 0..3 {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, 3);
        let description = match which {
            0 => described(&mut client, manager, &gamma22()),
            1 => client.create_windows_scrgb(manager).expect("a request"),
            _ => client.create_windows_bt2100(manager).expect("a request"),
        };
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert!(ready_identity(&client, description).is_some());
        client.get_information(description).expect("a request");
        assert_eq!(
            error_of(fixture.roundtrip(&mut client)),
            (DESCRIPTION.to_owned(), NO_INFORMATION),
            "creator {which}"
        );
    }
}

/// m5b-tables 1.4 (CM:1552-1562): a preferred description tells its primaries (xy and
/// name), transfer function, luminances, target volume and light levels once each, then
/// `done`; asking again tells the same (CM:1569-1570).
#[test]
fn the_preferred_descriptions_information_tells_each_parameter_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let hdr = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::St2084Pq),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Bt2020)),
        luminances: Some(Luminances::new(nits(0.0), nits(10000.0), nits(203.0)).expect("ok")),
        mastering_primaries: Some([[0.68, 0.32], [0.265, 0.69], [0.15, 0.06], [0.3127, 0.329]]),
        mastering_luminance: Some(MasteringLuminance::new(nits(0.05), nits(1000.0)).expect("ok")),
        max_cll: Some(nits(1000.0)),
        max_fall: Some(nits(400.0)),
        light_levels_within_mastering: false,
    })
    .expect("a description");
    fixture.state_mut().output_color_presented(output, hdr);
    let (mut client, manager) = bound(&mut fixture, 3);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let preferred = client
        .get_preferred_image_description(manager, toplevel)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(ready_identity(&client, preferred).is_some());
    let expected = [
        InformationEvent::Primaries(BT2020_XY),
        InformationEvent::PrimariesNamed(6),
        InformationEvent::TfNamed(11),
        InformationEvent::Luminances([0, 10000, 203]),
        InformationEvent::TargetPrimaries([
            680_000, 320_000, 265_000, 690_000, 150_000, 60_000, 312_700, 329_000,
        ]),
        InformationEvent::TargetLuminance([500, 1000]),
        InformationEvent::TargetMaxCll(1000),
        InformationEvent::TargetMaxFall(400),
        InformationEvent::Done,
    ];
    for _ in 0..2 {
        let info = client.get_information(preferred).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        assert_eq!(client.information_events(info), expected);
    }
}

/// m5b-tables 1.4's SDR row, as kokeWM describes an output until Q4 describes each from its
/// presented color: gamma22 on sRGB, 0.2 to the reference white of 203 cd/m², the target
/// the primaries' (no EDID read yet), no light levels.
#[test]
fn an_output_is_described_as_sdr_until_its_own_description_comes() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 1);
    let description = client
        .get_output_image_description(manager)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(ready_identity(&client, description).is_some());
    let info = client.get_information(description).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.information_events(info),
        [
            InformationEvent::Primaries(BT709_XY),
            InformationEvent::PrimariesNamed(1),
            InformationEvent::TfNamed(2),
            InformationEvent::Luminances([2000, 203, 203]),
            InformationEvent::TargetPrimaries(BT709_XY),
            InformationEvent::TargetLuminance([2000, 203]),
            InformationEvent::Done,
        ]
    );
}

/// m5b-tables 2.3 (CM:686-696): an output's description is ready while the output is there;
/// once it is gone the output's color object is inert and its description fails
/// `no_output`.
#[test]
fn an_outputs_description_fails_no_output_once_the_output_is_gone() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let first = fixture.output_ids()[0];
    let (mut client, manager) = bound(&mut fixture, 2);
    let output = client.get_color_output(manager, 0).expect("a request");
    let before = client
        .get_color_output_description(output)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(ready_identity(&client, before).is_some());
    fixture.remove_output(first);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let after = client
        .get_color_output_description(output)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("the client goes on");
    assert_eq!(failed_cause(&client, after), Some(Cause::NoOutput.into()));
}

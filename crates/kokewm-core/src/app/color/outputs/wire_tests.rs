// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m5b-plan Q4, m5b-tables 1.3–1.5 and 2.3): real Wayland clients ask the headless
//! fixture for its outputs' color objects: an output's image description is ready at once
//! with an identity of its version, its information is m5b-tables 1.4's, a change of what
//! the output shows is `image_description_changed` on every color object of it and then one
//! `wl_output.done`, an image description keeps what it was made with, and the objects of
//! an output that is gone are inert (`failed(no_output)`).

use koke_color::{DisplayLuminance, Nits, OutputColor, Primaries};
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries as WirePrimaries, TransferFunction,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::Cause;

use super::output_description;
use crate::testkit::client::{
    ClientColorManager, ClientColorOutput, ImageDescriptionEvent, InformationEvent,
    OutputColorEvent, TestClient,
};
use crate::testkit::fixture::Fixture;

fn nits(cd: f64) -> Nits {
    Nits::new(cd).expect("a luminance")
}

/// HDR10 on DP-2's display (its EDID's luminance, SDR white at 203).
fn hdr() -> OutputColor {
    OutputColor::Hdr10 {
        reference_white: nits(203.0),
        display: DisplayLuminance {
            peak: nits(1107.1),
            max_frame_average: nits(972.2),
            min: nits(0.1064),
        },
    }
}

/// A client with a manager bound at `version` and the color object of its first bound
/// output, the events so far taken.
fn color_output(
    fixture: &mut Fixture,
    version: u32,
) -> (TestClient, ClientColorManager, ClientColorOutput) {
    let mut client = fixture.connect().expect("a client");
    let manager = client.bind_color_manager(version).expect("a manager");
    let output = client.get_color_output(manager, 0).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_output_color_log();
    (client, manager, output)
}

/// BT.709's (sRGB's) xy, times a million.
const BT709: [i32; 8] = [
    640_000, 330_000, 300_000, 600_000, 150_000, 60_000, 312_700, 329_000,
];

/// BT.2020's xy, times a million.
const BT2020: [i32; 8] = [
    708_000, 292_000, 170_000, 797_000, 131_000, 46_000, 312_700, 329_000,
];

/// m5b-tables 1.3 and 1.5: an output's image description is ready at once: `ready2` with a
/// 64-bit identity for version 2 and 3, `ready` with a 32-bit one for version 1.
#[test]
fn an_outputs_description_is_ready_at_once_with_the_identity_of_its_version() {
    for version in 1..=3 {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, _, output) = color_output(&mut fixture, version);

        let description = client
            .get_color_output_description(output)
            .expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        let told = client.image_description_events(description);
        match (version, told) {
            (1, [ImageDescriptionEvent::Ready(identity)]) => {
                assert_ne!(*identity, 0);
            }
            (2 | 3, [ImageDescriptionEvent::Ready2(identity)]) => {
                assert_ne!(*identity, 0);
            }
            _ => panic!("v{version}: {told:?}"),
        }
    }
}

/// m5b-tables 1.4: the information of an SDR output's description, and of an HDR10 one's,
/// in the order sent, ending with `done`.
#[test]
fn an_outputs_information_is_what_its_screen_shows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, _, output) = color_output(&mut fixture, 3);
    let sdr = client
        .get_color_output_description(output)
        .expect("a request");
    let sdr_info = client.get_information(sdr).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.information_events(sdr_info),
        [
            InformationEvent::Primaries(BT709),
            InformationEvent::PrimariesNamed(WirePrimaries::Srgb.into()),
            InformationEvent::TfNamed(TransferFunction::Gamma22.into()),
            InformationEvent::Luminances([2000, 203, 203]),
            InformationEvent::TargetPrimaries(BT709),
            InformationEvent::TargetLuminance([2000, 203]),
            InformationEvent::Done,
        ]
    );

    let id = fixture.output_id();
    fixture
        .state_mut()
        .output_color_presented(id, output_description(&hdr(), Primaries::BT2020));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let hdr_description = client
        .get_color_output_description(output)
        .expect("a request");
    let hdr_info = client.get_information(hdr_description).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.information_events(hdr_info),
        [
            InformationEvent::Primaries(BT2020),
            InformationEvent::PrimariesNamed(WirePrimaries::Bt2020.into()),
            InformationEvent::TfNamed(TransferFunction::St2084Pq.into()),
            InformationEvent::Luminances([0, 10_000, 203]),
            InformationEvent::TargetPrimaries(BT2020),
            InformationEvent::TargetLuminance([1064, 1107]),
            InformationEvent::TargetMaxCll(1107),
            InformationEvent::TargetMaxFall(972),
            InformationEvent::Done,
        ]
    );
}

/// CM:652-660 (ADR-029 decision 34): a change of what an output shows is
/// `image_description_changed` on each color object of it, then one `wl_output.done`; the
/// same description again, and a change of another output, tell it nothing.
#[test]
fn a_change_is_image_description_changed_on_each_object_then_one_wl_output_done() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (mut client, manager, first) = color_output(&mut fixture, 2);
    let second = client.get_color_output(manager, 0).expect("a request");
    let other = client.get_color_output(manager, 1).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_output_color_log();
    let [id, other_id] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };

    fixture
        .state_mut()
        .output_color_presented(id, output_description(&hdr(), Primaries::BT2020));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.take_output_color_log(),
        [
            OutputColorEvent::Changed(first),
            OutputColorEvent::Changed(second),
            OutputColorEvent::Done(0),
        ]
    );
    fixture
        .state_mut()
        .output_color_presented(id, output_description(&hdr(), Primaries::BT2020));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.take_output_color_log(), [], "the same description");

    fixture
        .state_mut()
        .output_color_presented(other_id, output_description(&hdr(), Primaries::BT2020));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.take_output_color_log(),
        [OutputColorEvent::Changed(other), OutputColorEvent::Done(1)]
    );
}

/// CM:675-677: an image description keeps the description of its output from the time it
/// was made: one made before a change still tells the old one, with its old identity.
#[test]
fn an_old_image_description_keeps_telling_what_it_was_made_with() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, _, output) = color_output(&mut fixture, 3);
    let old = client
        .get_color_output_description(output)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    fixture
        .state_mut()
        .output_color_presented(id, output_description(&hdr(), Primaries::BT2020));
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let new = client
        .get_color_output_description(output)
        .expect("a request");
    let old_info = client.get_information(old).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_ne!(
        client.image_description_events(old),
        client.image_description_events(new),
        "another identity"
    );
    let told = client.information_events(old_info);
    assert!(
        told.contains(&InformationEvent::TfNamed(TransferFunction::Gamma22.into())),
        "{told:?}"
    );
}

/// m5b-tables 2.3 (ADR-029 decision 36): once its output is gone, a color object is inert:
/// its image descriptions fail with `no_output` and it is told no change; a color object
/// asked of a `wl_output` whose output is gone is inert from the start. The client goes on.
#[test]
fn the_color_object_of_an_output_that_is_gone_is_inert() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (mut client, manager, _) = color_output(&mut fixture, 3);
    let gone = client.get_color_output(manager, 1).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let [_, second] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };

    fixture.remove_output(second);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let description = client
        .get_color_output_description(gone)
        .expect("a request");
    let late = client.get_color_output(manager, 1).expect("a request");
    let late_description = client
        .get_color_output_description(late)
        .expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let no_output = [ImageDescriptionEvent::Failed(Cause::NoOutput.into())];
    assert_eq!(client.image_description_events(description), no_output);
    assert_eq!(client.image_description_events(late_description), no_output);
    assert_eq!(client.take_output_color_log(), []);
    fixture
        .map_toplevel(&mut client)
        .expect("the client goes on");
}

/// The color objects a client destroys are let go as others are made, not only when the
/// output's description changes: a client that makes and destroys them in a loop does not
/// make the compositor keep them all.
#[test]
fn destroyed_color_objects_are_let_go_as_new_ones_follow() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, first) = color_output(&mut fixture, 3);
    client.destroy_color_output(first).expect("a request");
    for _ in 0..16 {
        let object = client.get_color_output(manager, 0).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.destroy_color_output(object).expect("a request");
    }
    let kept = client.get_color_output(manager, 0).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let id = fixture.output_id();
    let followers = fixture.state().color.outputs.followers(id);
    assert_eq!(followers, 1, "only the living object is kept");

    fixture
        .state_mut()
        .output_color_presented(id, output_description(&hdr(), Primaries::BT2020));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.take_output_color_log(),
        [OutputColorEvent::Changed(kept), OutputColorEvent::Done(0)]
    );
}

/// CP-M5b-2 I3-02 (J-2683 revised): a destroyed color object is let go at once, not at the
/// next follow or change of the output's description: once a client destroyed all its
/// objects, the output has no follower.
#[test]
fn an_output_whose_color_objects_are_all_destroyed_has_no_follower() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, first) = color_output(&mut fixture, 3);
    let second = client.get_color_output(manager, 0).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    assert_eq!(fixture.state().color.outputs.followers(id), 2);

    client.destroy_color_output(first).expect("a request");
    client.destroy_color_output(second).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(fixture.state().color.outputs.followers(id), 0);
}

/// CP-M5b-2 I3-02: a client that disconnects leaves no follower behind.
#[test]
fn a_disconnected_clients_color_objects_are_let_go() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (client, manager, _first) = color_output(&mut fixture, 3);
    let mut client = client;
    client.get_color_output(manager, 0).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let id = fixture.output_id();
    assert_eq!(fixture.state().color.outputs.followers(id), 2);

    fixture.disconnect(client).expect("the client goes");
    assert_eq!(fixture.state().color.outputs.followers(id), 0);
}

/// One description, one identity (m5b-tables 1.5): what an output's color object hands out
/// is the record a surface on that output is told it prefers, before and after the output's
/// screen shows another description.
#[test]
fn an_outputs_description_is_the_record_its_surfaces_prefer() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager, output) = color_output(&mut fixture, 3);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let identities = |fixture: &mut Fixture, client: &mut TestClient| {
        let of_output = client
            .get_color_output_description(output)
            .expect("a request");
        let preferred = client
            .get_preferred_image_description(manager, toplevel)
            .expect("a request");
        fixture.roundtrip(client).expect("a roundtrip");
        (
            client.image_description_events(of_output).to_vec(),
            client.image_description_events(preferred).to_vec(),
        )
    };

    let (of_output, preferred) = identities(&mut fixture, &mut client);
    assert!(
        matches!(of_output[..], [ImageDescriptionEvent::Ready2(_)]),
        "{of_output:?}"
    );
    assert_eq!(of_output, preferred, "SDR");

    let id = fixture.output_id();
    fixture
        .state_mut()
        .output_color_presented(id, output_description(&hdr(), Primaries::BT2020));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (hdr_of_output, hdr_preferred) = identities(&mut fixture, &mut client);
    assert_eq!(hdr_of_output, hdr_preferred, "HDR10");
    assert_ne!(hdr_of_output, of_output, "another description");
}

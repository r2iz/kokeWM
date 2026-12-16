// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan Q3 and ADR-029 decision 19: a surface's preferred description is its main
//! output's (the output that paces its frame callbacks, `app::frame_callbacks`); when that
//! output or its description changes, each feedback of the surface is told once
//! (`preferred_changed2`, `preferred_changed` at version 1), what changes within one loop
//! iteration once at most. A preferred description a version cannot tell fails
//! `low_version` (m5b-tables 2.3).

use koke_color::{
    ImageDescription, Luminances, NamedPrimaries, Nits, ParametricParams, PrimariesParam, Tf,
};
use koke_geom::{Point, Rect};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::Cause;

use super::{bound, failed_cause, ready_identity};
use crate::app::policy::bridge::Effect;
use crate::input::OutputId;
use crate::testkit::client::{ImageDescriptionEvent, PreferredEvent, TestClient};
use crate::testkit::fixture::Fixture;
use crate::wm::ops::WmOp;

fn nits(v: f64) -> Nits {
    Nits::new(v).expect("a luminance")
}

/// An SDR description of reference white `reference` (cd/m²), unlike any other.
fn sdr(reference: f64) -> ImageDescription {
    ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::Gamma22),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Srgb)),
        luminances: Some(Luminances::new(nits(0.2), nits(reference), nits(reference)).expect("ok")),
        ..ParametricParams::default()
    })
    .expect("a description")
}

/// The two outputs of `Fixture::two_outputs`, described apart (left 120, right 300 cd/m²).
fn described_outputs() -> (Fixture, OutputId, OutputId) {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    for (output, reference) in [(left, 120.0), (right, 300.0)] {
        fixture
            .state_mut()
            .output_color_presented(output, sdr(reference));
    }
    (fixture, left, right)
}

/// Places the fixture's only window at `x`, as a policy's place command does, without a
/// loop iteration.
fn place(fixture: &mut Fixture, x: f64) {
    let windows = fixture.state().windows();
    let id = windows.iter().map(|(id, _)| id).next().expect("one window");
    let size = windows.world().windows[0].rect.size();
    let rect = Rect::new(Point::new(x, 0.0), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
}

/// The identity a fresh `get_preferred` of `feedback` is ready with.
fn preferred_now(
    fixture: &mut Fixture,
    client: &mut TestClient,
    feedback: crate::testkit::client::ClientColorFeedback,
) -> u64 {
    let description = client.get_preferred(feedback, false).expect("a request");
    fixture.roundtrip(client).expect("a roundtrip");
    ready_identity(client, description).expect("ready")
}

/// m5b-tables 1.3 (CM:846-859): a preferred description is ready with its version's event,
/// whether asked with `get_preferred` or `get_preferred_parametric` (kokeWM's are all
/// parametric), and both name the same record.
#[test]
fn the_preferred_description_is_ready_with_its_versions_identity_event() {
    for version in 1..=3 {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, version);
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        let feedback = client
            .get_color_feedback(manager, toplevel)
            .expect("a feedback");
        let plain = client.get_preferred(feedback, false).expect("a request");
        let parametric = client.get_preferred(feedback, true).expect("a request");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let events = client.image_description_events(plain).to_vec();
        match events.as_slice() {
            [ImageDescriptionEvent::Ready(id)] if version == 1 => assert_ne!(*id, 0),
            [ImageDescriptionEvent::Ready2(id)] if version > 1 => assert_ne!(*id, 0),
            other => panic!("v{version}: {other:?}"),
        }
        assert_eq!(client.image_description_events(parametric), events);
    }
}

/// ADR-029 decision 19: a window moved onto the other output (its main output changes) is
/// told the other output's description once, with the identity a new `get_preferred`
/// gives; nothing is told while it stays.
#[test]
fn the_preferred_changes_once_when_the_main_output_changes() {
    let (mut fixture, _, _) = described_outputs();
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let feedback = client
        .get_color_feedback(manager, toplevel)
        .expect("a feedback");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let on_left = preferred_now(&mut fixture, &mut client, feedback);
    assert!(
        client.preferred_events(feedback).is_empty(),
        "nothing changed"
    );

    place(&mut fixture, 1400.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let on_right = preferred_now(&mut fixture, &mut client, feedback);
    assert_ne!(on_right, on_left);
    assert_eq!(
        client.preferred_events(feedback),
        [PreferredEvent::Changed2(on_right)]
    );
}

/// Version 1's feedback is told the 32-bit identity, the one its `ready` gives.
#[test]
fn a_v1_feedback_is_told_the_32_bit_identity() {
    let (mut fixture, _, _) = described_outputs();
    let (mut client, manager) = bound(&mut fixture, 1);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let feedback = client
        .get_color_feedback(manager, toplevel)
        .expect("a feedback");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    place(&mut fixture, 1400.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let on_right = preferred_now(&mut fixture, &mut client, feedback);
    let narrow = u32::try_from(on_right).expect("32 bits");
    assert_eq!(
        client.preferred_events(feedback),
        [PreferredEvent::Changed(narrow)]
    );
}

/// ADR-029 decision 19: changes within one loop iteration are told together: moved there
/// and back, nothing; every feedback of the surface is told.
#[test]
fn changes_within_one_iteration_are_told_once_or_not_at_all() {
    let (mut fixture, _, _) = described_outputs();
    let (mut client, manager) = bound(&mut fixture, 3);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let feedbacks = [0, 1].map(|_| {
        client
            .get_color_feedback(manager, toplevel)
            .expect("a feedback")
    });
    fixture.roundtrip(&mut client).expect("a roundtrip");
    place(&mut fixture, 1400.0);
    place(&mut fixture, 0.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for feedback in feedbacks {
        assert!(
            client.preferred_events(feedback).is_empty(),
            "back where it was"
        );
    }
    place(&mut fixture, 1400.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for feedback in feedbacks {
        assert_eq!(client.preferred_events(feedback).len(), 1, "{feedback:?}");
    }
}

/// ADR-029 decision 19: a new description of the main output is told to the surfaces on it
/// once; the same description again tells nothing.
#[test]
fn a_new_description_of_the_main_output_is_told_once() {
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let feedback = client
        .get_color_feedback(manager, toplevel)
        .expect("a feedback");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    for _ in 0..2 {
        fixture
            .state_mut()
            .output_color_presented(output, sdr(250.0));
        fixture.roundtrip(&mut client).expect("a roundtrip");
    }
    let now = preferred_now(&mut fixture, &mut client, feedback);
    assert_eq!(
        client.preferred_events(feedback),
        [PreferredEvent::Changed2(now)]
    );
}

/// m5b-tables 2.3 (CM:690-694, :854-858): a preferred or output description that a version
/// cannot tell (compound_power_2_4 is from version 2) fails `low_version` there; version 2
/// is ready. No description kokeWM makes is one: the test makes it.
#[test]
fn a_description_a_version_cannot_tell_fails_low_version() {
    let compound = ImageDescription::parametric(ParametricParams {
        tf: Some(Tf::CompoundPower24),
        primaries: Some(PrimariesParam::Named(NamedPrimaries::Srgb)),
        ..ParametricParams::default()
    })
    .expect("a description");
    for version in [1, 2] {
        let mut fixture = Fixture::new().expect("a fixture");
        let output = fixture.output_id();
        fixture.state_mut().output_color_presented(output, compound);
        let (mut client, manager) = bound(&mut fixture, version);
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        let preferred = client
            .get_preferred_image_description(manager, toplevel)
            .expect("a request");
        let of_output = client
            .get_output_image_description(manager)
            .expect("a request");
        fixture.roundtrip(&mut client).expect("the client goes on");
        for description in [preferred, of_output] {
            if version == 1 {
                assert_eq!(
                    failed_cause(&client, description),
                    Some(Cause::LowVersion.into())
                );
            } else {
                assert!(ready_identity(&client, description).is_some());
            }
        }
    }
}

/// m5b-plan W2 (3 の 11; ADR-029 decision 19): the main output is the one that paces the
/// surface's frame callbacks, chosen as a move chooses the window's output: kept until the
/// other holds 1.5 times as much of the window. A window dragged across the edge is told the
/// other output's description once, when that output takes it, and not before; dragged back
/// as far, nothing (the hysteresis); further, the first output's once.
#[test]
fn the_main_output_follows_the_windows_output_and_its_hysteresis() {
    let (mut fixture, left, right) = described_outputs();
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let feedback = client
        .get_color_feedback(manager, toplevel)
        .expect("a feedback");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let surface = super::window_surface(&fixture);
    let width = fixture.state().windows().world().windows[0].rect.size().w();
    let edge = 1280.0;
    let main = |_: &Fixture| crate::app::State::primary_output(&surface);
    let step = |fixture: &mut Fixture, client: &mut TestClient, on_right: f64| {
        place(fixture, edge - (1.0 - on_right) * width);
        fixture.roundtrip(client).expect("a roundtrip");
        fixture.roundtrip(client).expect("a roundtrip");
        client.preferred_events(feedback).len()
    };

    assert_eq!(step(&mut fixture, &mut client, 0.2), 0);
    assert_eq!(main(&fixture), Some(left));
    assert_eq!(
        step(&mut fixture, &mut client, 0.55),
        0,
        "55 % is not 1.5 times 45 %"
    );
    assert_eq!(main(&fixture), Some(left));
    assert_eq!(step(&mut fixture, &mut client, 0.65), 1, "65 % is");
    assert_eq!(main(&fixture), Some(right));
    let on_right = preferred_now(&mut fixture, &mut client, feedback);
    assert_eq!(
        client.preferred_events(feedback),
        [PreferredEvent::Changed2(on_right)]
    );
    assert_eq!(
        step(&mut fixture, &mut client, 0.45),
        1,
        "kept: the hysteresis"
    );
    assert_eq!(main(&fixture), Some(right));
    assert_eq!(
        step(&mut fixture, &mut client, 0.35),
        2,
        "the left output takes it back"
    );
    assert_eq!(main(&fixture), Some(left));
    assert_eq!(
        fixture.state().paced_output(&surface),
        main(&fixture),
        "the output that paces its frame callbacks"
    );
}

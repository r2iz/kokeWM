// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan Q3: the protocol errors of a surface's color object and of its feedback
//! (m5b-tables 2.2): `surface_exists`, `render_intent`, `image_description`, and `inert`
//! for both once their wl_surface is gone. A ready description is always taken (CM:747-748),
//! also one sent right after its `create`.

use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::RenderIntent;

use super::{bound, described, error_of, gamma22, pq};
use crate::testkit::client::ParamsRequest;
use crate::testkit::fixture::Fixture;

const MANAGER: &str = "wp_color_manager_v1";
const SURFACE: &str = "wp_color_management_surface_v1";
const FEEDBACK: &str = "wp_color_management_surface_feedback_v1";
const PERCEPTUAL: u32 = 0;

/// m5b-tables 2.2 (CM:413-414): a second color object of one wl_surface is
/// `surface_exists`; once the first is destroyed another may be made.
#[test]
fn a_second_color_surface_of_a_surface_is_surface_exists() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let first = client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.destroy_color_surface(first).expect("a destroy");
    client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    fixture
        .roundtrip(&mut client)
        .expect("after the destroy, another");
    client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    assert_eq!(
        error_of(fixture.roundtrip(&mut client)),
        (MANAGER.to_owned(), 1)
    );
}

/// m5b-tables 2.2 (CM:756-760): an intent not offered (only perceptual is), or a number that
/// names none, is `render_intent`.
#[test]
fn an_intent_not_offered_is_render_intent() {
    for intent in [RenderIntent::Relative.into(), 99] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, 1);
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        let description = described(&mut client, manager, &gamma22());
        let surface = client
            .get_color_surface(manager, toplevel)
            .expect("a surface");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .set_surface_description(surface, description, intent)
            .expect("a set");
        assert_eq!(
            error_of(fixture.roundtrip(&mut client)),
            (SURFACE.to_owned(), 0),
            "{intent}"
        );
    }
}

/// m5b-tables 2.2 (CM:743-745): a description that is not ready (kokeWM's are ready or
/// failed as their request is handled, so: a failed one) is `image_description`.
#[test]
fn setting_a_failed_description_is_image_description() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 3);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let failed = described(
        &mut client,
        manager,
        &[
            ParamsRequest::TfNamed(2),
            ParamsRequest::Primaries([0, 0, 0, 0, 0, 0, 312_700, 329_000]),
        ],
    );
    let surface = client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    client
        .set_surface_description(surface, failed, PERCEPTUAL)
        .expect("a set");
    assert_eq!(
        error_of(fixture.roundtrip(&mut client)),
        (SURFACE.to_owned(), 1)
    );
}

/// CM:747-748, m5b-tables 2.2: a description set in the same burst as its `create` (before
/// the client saw `ready`) is ready by the time the set is handled, and taken.
#[test]
fn a_description_set_right_after_its_create_is_accepted() {
    for version in 1..=3 {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, version);
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        let surface = client
            .get_color_surface(manager, toplevel)
            .expect("a surface");
        let description = described(&mut client, manager, &pq());
        client
            .set_surface_description(surface, description, PERCEPTUAL)
            .expect("a set");
        client.commit(toplevel).expect("a commit");
        fixture.roundtrip(&mut client).expect("taken");
    }
}

/// m5b-tables 2.2 (CM:726, :782): once its wl_surface is gone, a color object is inert:
/// `set_image_description` and `unset_image_description` are `inert`; `destroy` is fine.
#[test]
fn an_inert_color_surface_refuses_set_and_unset_with_inert() {
    for unset in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, 2);
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        let description = described(&mut client, manager, &gamma22());
        let surface = client
            .get_color_surface(manager, toplevel)
            .expect("a surface");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .destroy_toplevel(toplevel)
            .expect("the wl_surface goes");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        if unset {
            client.unset_surface_description(surface).expect("an unset");
        } else {
            client
                .set_surface_description(surface, description, PERCEPTUAL)
                .expect("a set");
        }
        assert_eq!(
            error_of(fixture.roundtrip(&mut client)),
            (SURFACE.to_owned(), 2),
            "unset {unset}"
        );
    }
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let surface = client
        .get_color_surface(manager, toplevel)
        .expect("a surface");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .destroy_toplevel(toplevel)
        .expect("the wl_surface goes");
    client.destroy_color_surface(surface).expect("a destroy");
    fixture.roundtrip(&mut client).expect("destroy is fine");
}

/// m5b-tables 2.2 (CM:809, :827): once its wl_surface is gone, a feedback is inert: both
/// `get_preferred` and `get_preferred_parametric` are `inert`.
#[test]
fn an_inert_feedback_refuses_get_preferred_with_inert() {
    for parametric in [false, true] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager) = bound(&mut fixture, 2);
        let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
        let feedback = client
            .get_color_feedback(manager, toplevel)
            .expect("a feedback");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .destroy_toplevel(toplevel)
            .expect("the wl_surface goes");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client
            .get_preferred(feedback, parametric)
            .expect("a request");
        assert_eq!(
            error_of(fixture.roundtrip(&mut client)),
            (FEEDBACK.to_owned(), 0),
            "parametric {parametric}"
        );
    }
}

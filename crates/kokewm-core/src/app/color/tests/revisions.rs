// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan W7 (4.2's tables of invalidations and of roots; ADR-029 decision 39): each new
//! plan of a surface's color names the elements that draw it anew, whatever its buffer's
//! damage; and every kind of root a surface can have (a window's toplevel, popup and
//! subsurface, the cursor, a lock surface, a layer surface, an input method's popup) gets
//! one plan for its surface, which goes with the surface and lets its description go.

use std::os::unix::net::UnixStream;

use koke_resource::census::CensusSnapshot;
use smithay::backend::renderer::element::Id;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::{bound, described, gamma22, pq, window_surface};
use crate::app::census_keys::{COLOR_IMAGE_DESCRIPTIONS, COLOR_SURFACE_PLANS};
use crate::app::client::ClientCaps;
use crate::app::color::surface_color_plan;
use crate::testkit::client::{
    ClientColorManager, ClientSurface, LayerSpec, PopupParent, PopupSpec, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;

const PERCEPTUAL: u32 = 0;

/// The revision of `surface`'s plan and the id of its color elements.
fn element(surface: &WlSurface) -> (u64, Id) {
    let plan = surface_color_plan(surface).expect("a plan");
    (plan.revision.get(), plan.revision.element_id().clone())
}

/// ADR-029 decision 39 (PR-19): the elements that draw a surface in color take its
/// revision's id: the same while commits apply the same color (with new buffers too), a new
/// one with each new color (a commit of the description alone included), and never the
/// surface's own id, which its plain element keeps.
#[test]
fn the_color_elements_id_is_the_revisions() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut client, manager) = bound(&mut fixture, 2);
    let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
    let color = client
        .get_color_surface(manager, toplevel)
        .expect("a color object");
    let hdr = described(&mut client, manager, &pq());
    let sdr = described(&mut client, manager, &gamma22());
    client
        .set_surface_description(color, hdr, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let server = window_surface(&fixture);
    let (first, id) = element(&server);
    assert_ne!(id, Id::from_wayland_resource(&server), "not the surface's");

    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a new buffer, the same color");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(element(&server), (first, id.clone()));

    client
        .set_surface_description(color, sdr, PERCEPTUAL)
        .expect("a set");
    client.commit(toplevel).expect("the description alone");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (second, new_id) = element(&server);
    assert_eq!(second, first + 1);
    assert_ne!(new_id, id, "a new color, new elements");
    assert_ne!(new_id, Id::from_wayland_resource(&server));
}

/// The kinds of root of m5b-plan 4.2's table that a client's surface can be (a drag's icon
/// is a client's surface too, which the test client cannot reach; a snapshot's seed is the
/// compositor's).
#[derive(Copy, Clone, Debug)]
enum Root {
    Toplevel,
    Popup,
    Subsurface,
    Cursor,
    Lock,
    Layer,
    InputPopup,
}

/// A client of `fixture` with a drawn surface of `root`'s kind and a color manager: the
/// surface (a subsurface's is desynchronized, so that its own commits apply).
fn root_surface(
    fixture: &mut Fixture,
    root: Root,
) -> (TestClient, ClientColorManager, ClientSurface) {
    let mut client = match root {
        Root::InputPopup => input_method_client(fixture),
        _ => fixture.connect().expect("a client"),
    };
    let manager = client.bind_color_manager(2).expect("a manager");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let surface = match root {
        Root::Toplevel => {
            ClientSurface::from(fixture.map_toplevel(&mut client).expect("a toplevel"))
        }
        Root::Popup => {
            let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
            let popup = client
                .create_popup(
                    PopupParent::Toplevel(toplevel),
                    PopupSpec::at((4, 4), (16, 16)),
                )
                .expect("a popup");
            client.commit_popup(popup).expect("its initial commit");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            client
                .ack_popup_and_attach(popup, ShmContents::Zero)
                .expect("a drawn popup");
            ClientSurface::from(popup)
        }
        Root::Subsurface => {
            let toplevel = fixture.map_toplevel(&mut client).expect("a toplevel");
            let subsurface = client
                .create_subsurface(toplevel, (4, 4))
                .expect("a subsurface");
            client
                .attach_subsurface_shm(subsurface, ShmContents::Zero)
                .expect("a buffer");
            client
                .set_subsurface_sync(subsurface, false)
                .expect("desync");
            client.commit(toplevel).expect("the parent's commit");
            ClientSurface::from(subsurface)
        }
        Root::Cursor => {
            fixture.map_toplevel(&mut client).expect("a toplevel");
            fixture.pointer_at(10.0, 10.0);
            fixture.roundtrip(&mut client).expect("a roundtrip");
            client
                .set_cursor_surface((16, 16), (0, 0))
                .expect("a cursor surface");
            ClientSurface::Cursor
        }
        Root::Lock => {
            client.lock_session().expect("a lock");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            let surface = client.lock_surface("fixture-1").expect("a lock surface");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            client
                .ack_lock_surface_and_attach(surface)
                .expect("a drawn lock surface");
            ClientSurface::Lock(surface)
        }
        Root::Layer => {
            let layer = client
                .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30))
                .expect("a layer surface");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            client.ack_layer_and_attach(layer).expect("a drawn layer");
            ClientSurface::from(layer)
        }
        Root::InputPopup => {
            client.create_input_method().expect("an input method");
            ClientSurface::from(
                client
                    .create_input_popup((16, 16))
                    .expect("a popup surface"),
            )
        }
    };
    fixture.roundtrip(&mut client).expect("a roundtrip");
    (client, manager, surface)
}

/// A client with the input method's privilege.
fn input_method_client(fixture: &mut Fixture) -> TestClient {
    let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
    fixture
        .state_mut()
        .insert_client_with(server_end, ClientCaps::INPUT_METHOD)
        .expect("a privileged client");
    let mut client = TestClient::new(client_end).expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// The plans and the description records of `snapshot`.
fn counts(snapshot: &CensusSnapshot) -> [u64; 2] {
    [COLOR_SURFACE_PLANS, COLOR_IMAGE_DESCRIPTIONS].map(|key| snapshot.count(key))
}

/// m5b-plan 4.2's table of roots (PR-20), its decode and destruction columns: a surface of
/// each kind of root has its own plan once it commits with a color object (one plan however
/// often its color changes), and the plan goes with its client's surfaces, letting the
/// descriptions it held go (the client destroyed its own description objects before).
#[test]
fn every_kind_of_root_has_one_plan_per_surface_that_goes_with_it() {
    for root in [
        Root::Toplevel,
        Root::Popup,
        Root::Subsurface,
        Root::Cursor,
        Root::Lock,
        Root::Layer,
        Root::InputPopup,
    ] {
        let mut fixture = Fixture::new().expect("a fixture");
        let base = fixture.census();
        let (mut client, manager, surface) = root_surface(&mut fixture, root);
        assert_eq!(fixture.census().count(COLOR_SURFACE_PLANS), 0, "{root:?}");
        let color = client
            .get_color_surface(manager, surface)
            .expect("a color object");
        for requests in [pq(), gamma22()] {
            let description = described(&mut client, manager, &requests);
            client
                .set_surface_description(color, description, PERCEPTUAL)
                .expect("a set");
            client.commit_surface(surface).expect("a commit");
            client
                .destroy_image_description(description)
                .expect("a destroy");
            fixture.roundtrip(&mut client).expect("a roundtrip");
            assert_eq!(
                fixture.census().count(COLOR_SURFACE_PLANS),
                1,
                "{root:?}: one plan for the surface"
            );
        }
        assert!(
            fixture.census().count(COLOR_IMAGE_DESCRIPTIONS) > base.count(COLOR_IMAGE_DESCRIPTIONS),
            "{root:?}: the applied description is held"
        );

        fixture.disconnect(client).expect("the client goes");

        assert_eq!(counts(&fixture.census()), counts(&base), "{root:?}");
    }
}

/// J-2849 (m5b-plan 4.2's table of roots, its destruction column): a surface destroyed while
/// its client stays (a closed menu, a panel taken down) lets its plan go, and the
/// description it held, though its color object lives on (inert); the client's other
/// surfaces keep theirs.
#[test]
fn a_destroyed_surface_lets_its_plan_go_while_its_client_stays() {
    for root in [Root::Popup, Root::Layer] {
        let mut fixture = Fixture::new().expect("a fixture");
        let (mut client, manager, surface) = root_surface(&mut fixture, root);
        let color = client
            .get_color_surface(manager, surface)
            .expect("a color object");
        let description = described(&mut client, manager, &pq());
        client
            .set_surface_description(color, description, PERCEPTUAL)
            .expect("a set");
        client.commit_surface(surface).expect("a commit");
        client
            .destroy_image_description(description)
            .expect("a destroy");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let plans = fixture.census().count(COLOR_SURFACE_PLANS);
        let records = fixture.census().count(COLOR_IMAGE_DESCRIPTIONS);
        assert!(plans >= 1, "{root:?}");

        match surface {
            ClientSurface::Popup(popup) => client.destroy_popup(popup).expect("a destroy"),
            ClientSurface::Layer(layer) => {
                client.destroy_layer_surface(layer).expect("a destroy");
            }
            other => panic!("{other:?}"),
        }
        fixture.roundtrip(&mut client).expect("a roundtrip");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(
            fixture.census().count(COLOR_SURFACE_PLANS),
            plans - 1,
            "{root:?}: the surface's plan went"
        );
        assert!(
            fixture.census().count(COLOR_IMAGE_DESCRIPTIONS) < records,
            "{root:?}: its description went with it"
        );
        // The roundtrips above went through: the client stays.
    }
}

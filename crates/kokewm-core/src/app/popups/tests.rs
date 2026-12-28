// SPDX-License-Identifier: GPL-3.0-or-later
//! Popups against the headless fixture (m2-plan 5, stage 1, A5): where they are configured,
//! their grab of the keyboard and the pointer, their dismissal, the outputs they are on,
//! and the census.

use koke_geom::{Point, Rect};
use tracing::Level;
use wayland_protocols::xdg::shell::client::xdg_positioner::{
    Anchor, ConstraintAdjustment, Gravity,
};

use crate::app::census_keys::POPUPS;
use crate::app::focus::{FocusTarget, Hit};
use crate::app::policy::bridge::Effect;
use crate::assert_census_eq;
use crate::elements::scene::surface_elements;
use crate::testkit::client::{
    ClientPopup, ClientSurface, ClientToplevel, DecorationMode, PopupConfigure, PopupParent,
    PopupSpec, SeatEvent, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_A, KEY_LEFTMETA};
use crate::testkit::log_capture::{LoggedEvent, capture};
use crate::testkit::recording::RecordingRenderer;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The size of the menus the tests open.
const MENU: (i32, i32) = (100, 50);

/// The wl_output names of the outputs of `Fixture::two_outputs`: the left one at 1.5
/// (1280x800 logical at the origin) and the right one at 1 (from x = 1280).
const LEFT: &str = "fixture-1";
const RIGHT: &str = "fixture-2";

/// A fixture with one client and its window (64x48 at the origin), which has the focus.
fn one_window() -> (Fixture, TestClient, ClientToplevel) {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    (fixture, client, toplevel)
}

/// The id of the window added `n`th (none was removed before).
fn window(fixture: &Fixture, n: usize) -> WindowId {
    fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .nth(n)
        .expect("a window")
}

/// Moves window `id` to `loc` at its size, as a policy's place command does.
fn place(fixture: &mut Fixture, client: &mut TestClient, id: WindowId, loc: (f64, f64)) {
    let size = fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .find(|w| w.id == id)
        .expect("a window")
        .rect
        .size();
    let rect = Rect::new(Point::new(loc.0, loc.1), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    fixture.roundtrip(client).expect("a roundtrip");
}

/// A buffer of `size`.
fn buffer(size: (i32, i32)) -> ShmContents {
    ShmContents::SizedPattern {
        width: size.0,
        height: size.1,
    }
}

/// Creates a popup of `parent` placed by `spec` and maps it (its initial commit, then a
/// buffer of `spec`'s size once configured), asking for a grab before the initial commit if
/// `grab`.
pub(super) fn map_popup(
    fixture: &mut Fixture,
    client: &mut TestClient,
    parent: PopupParent,
    spec: PopupSpec,
    grab: bool,
) -> ClientPopup {
    let popup = client.create_popup(parent, spec).expect("a popup");
    if grab {
        client.grab_popup(popup).expect("a grab request");
    }
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_popup_and_attach(popup, buffer(spec.size))
        .expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    popup
}

/// A fixture whose one window holds the grab of a menu at (10, 10) on it, opened by a
/// click there.
fn grabbing_menu() -> (Fixture, TestClient, ClientToplevel, ClientPopup) {
    let (mut fixture, mut client, toplevel) = one_window();
    let menu = open_grabbing_menu(&mut fixture, &mut client, toplevel);
    (fixture, client, toplevel, menu)
}

fn open_grabbing_menu(
    fixture: &mut Fixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
) -> ClientPopup {
    fixture.click(10.0, 10.0);
    fixture.roundtrip(client).expect("a roundtrip");
    map_popup(
        fixture,
        client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((10, 10), MENU),
        true,
    )
}

fn configured(at: (i32, i32), size: (i32, i32)) -> Option<PopupConfigure> {
    Some(PopupConfigure { at, size })
}

/// Whether a popup's grab holds the keyboard.
fn popup_owns_keyboard(fixture: &Fixture) -> bool {
    matches!(
        fixture.state().keyboard_owner(),
        Some(FocusTarget::Popup(_))
    )
}

#[test]
fn a_popup_is_configured_where_its_positioner_puts_it() {
    let (mut fixture, mut client, toplevel) = one_window();
    let spec = PopupSpec {
        anchor_rect: [10, 20, 30, 10],
        anchor: Anchor::BottomLeft,
        ..PopupSpec::at((0, 0), MENU)
    };
    let popup = client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.popup_configure(popup),
        configured((10, 30), MENU),
        "below the anchor rectangle, from its left edge"
    );
}

/// A popup that would leave its output is flipped, slid or resized as its positioner
/// allows, into the output (1280x800 at the origin): here a 200x100 menu at the bottom
/// right corner of a window at (1100, 700), 84 too far right and 48 too far down.
#[test]
fn a_popup_is_kept_on_its_output_as_its_positioner_allows() {
    let cases = [
        (ConstraintAdjustment::empty(), (64, 48), (200, 100)),
        (ConstraintAdjustment::FlipX, (-200, 48), (200, 100)),
        (ConstraintAdjustment::FlipY, (64, -100), (200, 100)),
        (
            ConstraintAdjustment::FlipX | ConstraintAdjustment::FlipY,
            (-200, -100),
            (200, 100),
        ),
        (ConstraintAdjustment::SlideX, (-20, 48), (200, 100)),
        (ConstraintAdjustment::SlideY, (64, 0), (200, 100)),
        (ConstraintAdjustment::ResizeX, (64, 48), (116, 100)),
        (ConstraintAdjustment::ResizeY, (64, 48), (200, 52)),
    ];
    for (adjust, at, size) in cases {
        let (mut fixture, mut client, toplevel) = one_window();
        let id = window(&fixture, 0);
        place(&mut fixture, &mut client, id, (1100.0, 700.0));
        let spec = PopupSpec {
            size: (200, 100),
            anchor_rect: [0, 0, 64, 48],
            anchor: Anchor::BottomRight,
            gravity: Gravity::BottomRight,
            adjust,
            offset: (0, 0),
            reactive: false,
        };
        let popup = client
            .create_popup(PopupParent::Toplevel(toplevel), spec)
            .expect("a popup");
        client.commit_popup(popup).expect("the initial commit");
        fixture.roundtrip(&mut client).expect("a roundtrip");

        assert_eq!(
            client.popup_configure(popup),
            configured(at, size),
            "{adjust:?}"
        );
    }
}

/// A nested popup's position is in its parent popup's coordinates, and so is the output it
/// is kept on: the menu at x = 1100 (100 into a window at 1000) opens a 200 wide submenu at
/// its right edge, which slides 120 left to end at the output's edge (1280).
#[test]
fn a_nested_popup_is_kept_on_the_output_from_where_its_parent_is() {
    let (mut fixture, mut client, toplevel) = one_window();
    let id = window(&fixture, 0);
    place(&mut fixture, &mut client, id, (1000.0, 0.0));
    let menu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((100, 0), (100, 100)),
        false,
    );
    let spec = PopupSpec {
        adjust: ConstraintAdjustment::SlideX,
        ..PopupSpec::at((100, 0), (200, 50))
    };
    let submenu = client
        .create_popup(PopupParent::Popup(menu), spec)
        .expect("a popup");
    client.commit_popup(submenu).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.popup_configure(submenu),
        configured((-20, 0), (200, 50))
    );
}

/// A popup is kept on the output its anchor is on: here the right one, from x = 1280,
/// whose right edge (2560) the menu slides back to.
#[test]
fn a_popup_is_kept_on_the_output_of_its_anchor() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let id = window(&fixture, 0);
    place(&mut fixture, &mut client, id, (2400.0, 0.0));
    let spec = PopupSpec {
        adjust: ConstraintAdjustment::SlideX,
        ..PopupSpec::at((60, 0), (200, 50))
    };
    let popup = client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.popup_configure(popup),
        configured((-40, 0), (200, 50))
    );
}

/// A reactive popup is placed again when its window moves, and configured again if its
/// place changed; another popup moves with its window as it is.
#[test]
fn a_reactive_popup_is_placed_again_when_its_window_moves() {
    let (mut fixture, mut client, toplevel) = one_window();
    let spec = PopupSpec {
        adjust: ConstraintAdjustment::SlideX,
        ..PopupSpec::at((40, 0), (200, 50))
    };
    let reactive = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec {
            reactive: true,
            ..spec
        },
        false,
    );
    let fixed = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        spec,
        false,
    );
    let id = window(&fixture, 0);

    // Up to the output's right edge (1280): no change.
    place(&mut fixture, &mut client, id, (1040.0, 0.0));
    assert!(!client.is_popup_configured(reactive));

    // 100 past it: slid back.
    place(&mut fixture, &mut client, id, (1140.0, 0.0));
    assert!(client.is_popup_configured(reactive));
    assert_eq!(
        client.popup_configure(reactive),
        configured((-60, 0), (200, 50))
    );
    assert!(!client.is_popup_configured(fixed));
    assert_eq!(
        client.popup_configure(fixed),
        configured((40, 0), (200, 50))
    );
}

#[test]
fn a_repositioned_popup_is_configured_again_with_its_token() {
    let (mut fixture, mut client, toplevel) = one_window();
    let popup = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((10, 10), MENU),
        false,
    );

    client
        .reposition_popup(popup, PopupSpec::at((20, 5), (80, 40)), 7)
        .expect("a reposition request");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popup_repositioned(popup), Some(7));
    assert_eq!(client.popup_configure(popup), configured((20, 5), (80, 40)));
    assert!(
        client.is_popup_configured(popup),
        "a configure to acknowledge"
    );
}

#[test]
fn a_popup_of_a_turned_window_keeps_its_screen_position() {
    let (mut fixture, mut client, toplevel) = one_window();
    let popup = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((40, 30), MENU),
        false,
    );
    let id = window(&fixture, 0);
    fixture
        .state_mut()
        .fx_mut()
        .set_rotation(id, std::f64::consts::FRAC_PI_2);
    fixture.pointer_at(50.0, 40.0);
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(client.pointer_focus(), Some(ClientSurface::Popup(popup)));
    assert_eq!(client.pointer_position().unwrap().1, (10.0, 10.0));
    fixture.pointer_at(20.0, 40.0);
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert_eq!(client.pointer_position().unwrap().1, (48.0, 36.0));
}

/// A popup is drawn in front of its window, and the pointer is on it there, also where it
/// reaches past the window.
#[test]
fn a_popup_is_drawn_and_hit_in_front_of_its_window() {
    let (mut fixture, mut client, toplevel) = one_window();
    let popup = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((40, 30), MENU),
        false,
    );
    let frame = fixture
        .state()
        .output_frame(fixture.output_id())
        .expect("an output");

    let placed = surface_elements(
        &mut RecordingRenderer::new(),
        &fixture.state().scene_snapshot(),
        &frame,
        &crate::elements::color::SceneColor::default(),
    );
    let rects: Vec<(i32, i32, i32, i32)> = placed
        .elements
        .iter()
        .map(|e| {
            let g = smithay::backend::renderer::element::Element::geometry(e, 1.0.into());
            (g.loc.x, g.loc.y, g.size.w, g.size.h)
        })
        .collect();
    assert_eq!(
        rects,
        [(40, 30, MENU.0, MENU.1), (0, 0, 64, 48)],
        "the popup, then its window"
    );

    // Past the window, and where both are.
    for at in [(120.0, 70.0), (50.0, 40.0)] {
        let hit = fixture.state().hit(Point::new(at.0, at.1));
        let Some(Hit::Surface {
            target: FocusTarget::Window(id),
            origin,
            ..
        }) = hit
        else {
            panic!("a window's surface at {at:?}: {hit:?}");
        };
        assert_eq!(id, window(&fixture, 0));
        assert_eq!(
            origin,
            Point::new(40.0, 30.0),
            "the popup's corner, at {at:?}"
        );
    }
    fixture.pointer_at(120.0, 70.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.pointer_focus(), Some(ClientSurface::Popup(popup)));
}

/// I6 note: a menu that maps under a pointer that does not move takes the pointer (a click
/// there without a motion goes to it), and gives it back to its window when it goes.
#[test]
fn a_popup_that_maps_under_a_still_pointer_takes_it() {
    let (mut fixture, mut client, toplevel) = one_window();
    fixture.pointer_at(30.0, 30.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );

    let menu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((10, 10), MENU),
        false,
    );
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.pointer_focus(), Some(ClientSurface::Popup(menu)));

    client.destroy_popup(menu).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.pointer_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

#[test]
fn keys_go_to_the_popup_that_grabs_them() {
    let (mut fixture, mut client, _toplevel, menu) = grabbing_menu();
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(menu)));
    assert!(popup_owns_keyboard(&fixture));
    client.take_seat_events();

    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(menu)));
    assert!(client.popups_done().is_empty());
}

/// A click on the menu goes to it and keeps the grab.
#[test]
fn a_click_on_the_grabbing_popup_keeps_it() {
    let (mut fixture, mut client, _toplevel, menu) = grabbing_menu();

    fixture.click(50.0, 30.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(client.popups_done().is_empty());
    assert_eq!(client.pointer_focus(), Some(ClientSurface::Popup(menu)));
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(menu)));
    assert!(popup_owns_keyboard(&fixture));
}

/// A click where no surface of the menu's client is dismisses the menu, and the keyboard
/// goes back to its window.
#[test]
fn a_click_outside_dismisses_the_grabbing_popup() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();

    fixture.click(600.0, 400.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [menu]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert!(!popup_owns_keyboard(&fixture));
    client.destroy_popup(menu).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.take_seat_events();
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

/// A click on another client's window dismisses the menu; that window takes the focus and
/// gets the click.
#[test]
fn a_click_on_another_window_dismisses_the_grabbing_popup() {
    let (mut fixture, mut client, toplevel) = one_window();
    let mut other = fixture.connect().expect("a client");
    let other_toplevel = fixture.map_toplevel(&mut other).expect("a mapped toplevel");
    let other_id = window(&fixture, 1);
    place(&mut fixture, &mut other, other_id, (500.0, 300.0));
    fixture.click(10.0, 10.0);
    fixture
        .settle(&mut [&mut client, &mut other])
        .expect("settled");
    let menu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((10, 10), MENU),
        true,
    );
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(menu)));
    other.take_seat_events();

    fixture.click(510.0, 310.0);
    fixture
        .settle(&mut [&mut client, &mut other])
        .expect("settled");

    assert_eq!(client.popups_done(), [menu]);
    assert_eq!(client.keyboard_focus(), None);
    assert_eq!(fixture.state().window_focus(), Some(other_id));
    assert_eq!(
        other.keyboard_focus(),
        Some(ClientSurface::Toplevel(other_toplevel))
    );
    assert_eq!(
        other.pointer_focus(),
        Some(ClientSurface::Toplevel(other_toplevel))
    );
    assert!(
        other.seat_events().contains(&SeatEvent::Button {
            button: BTN_LEFT,
            pressed: true
        }),
        "the click reaches the other window: {:?}",
        other.seat_events()
    );
}

/// A new window that takes the focus ends the grab of another window's menu.
#[test]
fn a_new_window_with_the_focus_dismisses_the_grabbing_popup() {
    let (mut fixture, mut client, _toplevel, menu) = grabbing_menu();
    let mut other = fixture.connect().expect("a client");

    let other_toplevel = fixture.map_toplevel(&mut other).expect("a mapped toplevel");
    fixture
        .settle(&mut [&mut client, &mut other])
        .expect("settled");

    assert_eq!(client.popups_done(), [menu]);
    assert_eq!(
        other.keyboard_focus(),
        Some(ClientSurface::Toplevel(other_toplevel))
    );
    assert!(!popup_owns_keyboard(&fixture));
}

/// A grab whose pointer grab another took (a move or a drag, say) ends when the focus is
/// followed next: the menu is dismissed and the keyboard goes back to its window.
#[test]
fn a_grab_whose_pointer_another_took_ends() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();
    let state = fixture.state_mut();
    let pointer = state.seat.pointer.clone();
    pointer.unset_grab(
        state,
        smithay::utils::SERIAL_COUNTER.next_serial(),
        smithay::backend::input::InputTime::from_micros(0),
    );

    fixture.state_mut().follow_focus();
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [menu]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert!(!popup_owns_keyboard(&fixture));
}

/// A move started with Mod+drag on the menu's window takes the pointer, which ends the menu's
/// grab at once (`app::interactive` follows the focus): the menu is dismissed and the
/// keyboard goes back to its window.
#[test]
fn a_move_of_the_window_ends_the_grab() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();

    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(5.0, 5.0);
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [menu]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert!(!popup_owns_keyboard(&fixture));
    fixture.pointer_at(105.0, 55.0);
    fixture.button(BTN_LEFT, false);
    fixture.key(KEY_LEFTMETA, false);
    let world = fixture.state().windows().world();
    assert_eq!(world.windows[0].rect.origin(), Point::new(100.0, 50.0));
}

/// The grab a menu keeps after its click is no press that holds the window: its client moves it
/// with that nowhere.
#[test]
fn a_grab_after_its_click_moves_no_window() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();
    client.request_move(toplevel).expect("a request");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(!fixture.state().interactive.is_active());
    assert!(popup_owns_keyboard(&fixture));
    assert_eq!(client.popups_done(), []);
    fixture.pointer_at(105.0, 55.0);
    let world = fixture.state().windows().world();
    assert_eq!(world.windows[0].rect.origin(), Point::new(0.0, 0.0));
    let _open = menu;
}

/// A window that kokeWM decorates keeps its popups on the output from its geometry, not
/// from its frame: here a menu slid up to end at the output's bottom edge (800), from a
/// window whose geometry is at (4, 28) inside its frame at the origin.
#[test]
fn a_decorated_windows_popup_is_kept_on_the_output_from_its_geometry() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let spec = PopupSpec {
        adjust: ConstraintAdjustment::SlideY,
        ..PopupSpec::at((10, 760), MENU)
    };

    let popup = client
        .create_popup(PopupParent::Toplevel(toplevel), spec)
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popup_configure(popup), configured((10, 722), MENU));
}

/// When the client closes its menu, the keyboard goes back to the menu's window.
#[test]
fn the_keyboard_goes_back_when_the_grabbing_popup_closes() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();

    client.destroy_popup(menu).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert!(!popup_owns_keyboard(&fixture));
    assert!(client.popups_done().is_empty(), "the client closed it");
}

/// A submenu grabs from its menu; a click outside dismisses both, the submenu first, and the
/// keyboard goes back to the window. Closing only the submenu gives the keys back to the
/// menu.
#[test]
fn a_chain_of_grabbing_popups_is_dismissed_together() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();
    let submenu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Popup(menu),
        PopupSpec::at((100, 0), MENU),
        true,
    );
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(submenu)));

    client.destroy_popup(submenu).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(menu)));

    let submenu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Popup(menu),
        PopupSpec::at((100, 0), MENU),
        true,
    );
    fixture.click(600.0, 400.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [submenu, menu]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert!(!popup_owns_keyboard(&fixture));
}

/// CP2's review ELH-R2 of chapter 151: the client unmaps the top popup of a grabbing chain
/// with a null buffer (a toolkit hiding a submenu): only that popup goes, as when it destroys
/// it, and the keyboard goes back to the menu below it (J-12208).
#[test]
fn an_unmapped_top_of_a_chain_lets_only_its_own_grab_go() {
    let (mut fixture, mut client, _toplevel, menu) = grabbing_menu();
    let submenu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Popup(menu),
        PopupSpec::at((100, 0), MENU),
        true,
    );
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(submenu)));

    client.unmap_popup(submenu).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.popups_done(),
        [submenu],
        "only the submenu is dismissed"
    );
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(menu)));
    assert!(popup_owns_keyboard(&fixture));
}

/// FP-1 of chapter 151's CP2 verification (ELH-R2's other branch): the client unmaps the
/// menu below a grabbing submenu with a null buffer: the whole chain goes, the submenu first,
/// and the keyboard goes back to the window.
#[test]
fn an_unmapped_popup_below_the_top_ends_the_whole_chain() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();
    let submenu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Popup(menu),
        PopupSpec::at((100, 0), MENU),
        true,
    );
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(submenu)));

    client.unmap_popup(menu).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [submenu, menu]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert!(!popup_owns_keyboard(&fixture));
}

/// FP-1 (ELH-R2's repeat): a grabbing submenu that has no buffer yet is below the top (its
/// client mapped a popup of it first, which xdg-shell does not allow and Smithay takes). When
/// the top popup is unmapped, the submenu goes with it, and the keyboard goes back to the
/// menu, which keeps the grab.
#[test]
fn an_unmapped_top_takes_the_grabbing_popups_below_it_without_a_buffer() {
    let (mut fixture, mut client, _toplevel, menu) = grabbing_menu();
    let submenu = client
        .create_popup(PopupParent::Popup(menu), PopupSpec::at((100, 0), MENU))
        .expect("a popup");
    client.grab_popup(submenu).expect("a grab request");
    client.commit_popup(submenu).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let leaf = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Popup(submenu),
        PopupSpec::at((100, 0), MENU),
        true,
    );
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(leaf)));

    client.unmap_popup(leaf).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [leaf, submenu]);
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(menu)));
    assert!(popup_owns_keyboard(&fixture));
}

/// FP-1: after its top popup was unmapped, the rest of the chain keeps the grab: a click
/// outside dismisses the menu, and the keyboard goes back to the window.
#[test]
fn a_click_outside_after_an_unmapped_top_dismisses_the_rest_of_the_chain() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();
    let submenu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Popup(menu),
        PopupSpec::at((100, 0), MENU),
        true,
    );
    client.unmap_popup(submenu).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.popups_done(), [submenu]);

    fixture.click(600.0, 400.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [submenu, menu]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert!(!popup_owns_keyboard(&fixture));
}

/// A grab of a popup whose window does not have the focus is refused: the popup is
/// dismissed at once and the keyboard stays.
#[test]
fn a_grab_from_a_window_without_the_focus_is_dismissed() {
    let (mut fixture, mut client, back) = one_window();
    fixture.click(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let front = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(front))
    );

    let menu = client
        .create_popup(PopupParent::Toplevel(back), PopupSpec::at((10, 10), MENU))
        .expect("a popup");
    client.grab_popup(menu).expect("a grab request");
    client.commit_popup(menu).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [menu]);
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(front))
    );
    assert!(!popup_owns_keyboard(&fixture));
}

/// B6-04: a grab needs the serial of an input event its client got. One the client made up
/// is refused (the popup is dismissed), even from the window with the focus, which a new
/// window has without a click.
#[test]
fn a_grab_with_a_serial_the_client_never_got_is_dismissed() {
    let (mut fixture, mut client, toplevel) = one_window();

    let menu = client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            PopupSpec::at((10, 10), MENU),
        )
        .expect("a popup");
    client
        .grab_popup_with_serial(menu, 0xdead_beef)
        .expect("a grab request");
    client.commit_popup(menu).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.popups_done(), [menu]);
    assert!(!popup_owns_keyboard(&fixture));
    assert!(!fixture.state().seat.pointer.is_grabbed());
    assert_eq!(
        client.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

/// B6-04: nor does a grab on another client's press hold (a client may guess its serial).
#[test]
fn a_grab_with_another_clients_press_serial_is_dismissed() {
    let (mut fixture, mut pressed, _) = one_window();
    fixture.click(10.0, 10.0);
    fixture.roundtrip(&mut pressed).expect("a roundtrip");
    let serial = pressed.press_serial().expect("the press");
    let mut other = fixture.connect().expect("a client");
    let other_window = fixture.map_toplevel(&mut other).expect("a mapped toplevel");
    fixture
        .settle(&mut [&mut pressed, &mut other])
        .expect("settled");
    assert_eq!(
        other.keyboard_focus(),
        Some(ClientSurface::Toplevel(other_window))
    );

    let menu = other
        .create_popup(
            PopupParent::Toplevel(other_window),
            PopupSpec::at((10, 10), MENU),
        )
        .expect("a popup");
    other
        .grab_popup_with_serial(menu, serial)
        .expect("a grab request");
    other.commit_popup(menu).expect("the initial commit");
    fixture.roundtrip(&mut other).expect("a roundtrip");

    assert_eq!(other.popups_done(), [menu]);
    assert!(!popup_owns_keyboard(&fixture));
    assert!(!fixture.state().seat.pointer.is_grabbed());
    assert_eq!(
        other.keyboard_focus(),
        Some(ClientSurface::Toplevel(other_window))
    );
}

/// A menu opened from the keyboard grabs on the serial of the key's press, which holds.
#[test]
fn a_grab_with_a_key_press_serial_holds() {
    let (mut fixture, mut client, toplevel) = one_window();
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let menu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((10, 10), MENU),
        true,
    );

    assert!(client.popups_done().is_empty());
    assert_eq!(client.keyboard_focus(), Some(ClientSurface::Popup(menu)));
    assert!(popup_owns_keyboard(&fixture));
}

/// The popups of a window that unmaps are dismissed, grabbing or not, and the keyboard
/// leaves them.
#[test]
fn the_popups_of_a_window_that_unmaps_are_dismissed() {
    let (mut fixture, mut client, toplevel, menu) = grabbing_menu();
    let tooltip = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((0, 40), (40, 10)),
        false,
    );

    client.unmap(toplevel).expect("unmapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let mut done = client.popups_done().to_vec();
    done.sort_by_key(|p| *p == tooltip);
    assert_eq!(done, [menu, tooltip]);
    assert_eq!(client.keyboard_focus(), None);
    assert!(!popup_owns_keyboard(&fixture));
}

/// A popup is on the outputs its surface overlaps, where the window draws it: offset by the
/// window geometry of its window and by its own (client-side shadows), not by its position
/// alone. The window's geometry starts 20 into its surface and the menu's 10 into its own,
/// so the menu's surface is 30 right of the window's geometry, and 40 wide.
#[test]
fn a_popup_is_on_the_outputs_it_overlaps() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |c, t| {
            c.set_window_geometry(t, [20, 10, 40, 30])
        })
        .expect("a mapped toplevel");
    let id = window(&fixture, 0);
    place(&mut fixture, &mut client, id, (1205.0, 100.0));
    let menu = client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            PopupSpec::at((40, 0), (30, 30)),
        )
        .expect("a popup");
    client
        .set_popup_window_geometry(menu, [10, 0, 30, 30])
        .expect("a geometry");
    client.commit_popup(menu).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_popup_and_attach(menu, buffer((40, 30)))
        .expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    // (the window's geometry at x, the outputs the menu's surface is on)
    let cases = [
        // 1235 to 1275.
        (1205.0, vec![LEFT]),
        // 1245 to 1285.
        (1215.0, vec![LEFT, RIGHT]),
        // 1285 to 1325.
        (1255.0, vec![RIGHT]),
    ];
    for (x, outputs) in cases {
        place(&mut fixture, &mut client, id, (x, 100.0));
        assert_eq!(
            client.popup_output_names(menu),
            outputs,
            "the window at {x}"
        );
    }
    // The window's surface from 1235 to 1299.
    assert_eq!(client.entered_output_names(toplevel), [LEFT, RIGHT]);

    // A popup leaves the outputs with its window.
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.popup_output_names(menu).is_empty());
}

/// A client may hide a popup by letting its xdg_popup and xdg_surface go and keep its
/// surface for the next one, committing it in between without a buffer (Qt does for each
/// tooltip and menu it hides; S5 logged an ERROR for each): that commit is no error and
/// logs none, and the surface is a popup again later.
#[test]
fn a_hidden_popups_surface_commits_without_its_role_and_shows_again() {
    let (mut fixture, mut client, toplevel) = one_window();
    let base = fixture.census();
    let tooltip = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((0, 40), (40, 10)),
        false,
    );

    client.hide_popup(tooltip).expect("hidden");
    let (roundtrip, log) = capture(|| fixture.roundtrip(&mut client));

    assert!(roundtrip.is_ok(), "{roundtrip:?}");
    assert_eq!(log.at_or_above(Level::WARN), Vec::<&LoggedEvent>::new());
    assert_eq!(fixture.census().count(POPUPS), base.count(POPUPS));
    let again = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((0, 40), (40, 10)),
        false,
    );
    assert_eq!(client.popup_configure(again), configured((0, 40), (40, 10)));
    assert_eq!(fixture.census().count(POPUPS), base.count(POPUPS) + 1);
}

/// Popups are counted while they live, and the census is back to its start once their
/// client went, here while its chain held the grab: the next client gets the keys.
#[test]
fn popups_leave_the_census_as_it_was() {
    let mut fixture = Fixture::new().expect("a fixture");
    let base = fixture.census();
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    fixture.click(10.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let menu = map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Toplevel(toplevel),
        PopupSpec::at((10, 10), MENU),
        true,
    );
    map_popup(
        &mut fixture,
        &mut client,
        PopupParent::Popup(menu),
        PopupSpec::at((100, 0), MENU),
        true,
    );
    assert_eq!(fixture.census().count(POPUPS), 2);
    assert!(popup_owns_keyboard(&fixture));

    fixture.disconnect(client).expect("disconnected");

    assert_census_eq!(base, fixture.census());
    assert_eq!(fixture.state().keyboard_owner(), None);
    let mut next = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut next).expect("a mapped toplevel");
    next.take_seat_events();
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut next).expect("a roundtrip");
    assert_eq!(next.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert_eq!(
        next.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

/// A popup is kept in the area that has its anchor, else in the nearest one.
#[test]
fn the_area_a_popup_is_kept_in_has_its_anchor_or_is_nearest() {
    let rect = |x, y, w, h| {
        Rect::new(
            Point::new(x, y),
            koke_geom::Size::new(w, h).expect("a size"),
        )
        .expect("a rect")
    };
    let left = rect(0, 0, 1280, 800);
    let right = rect(1280, 360, 1920, 1080);
    let areas = [left, right];
    // (the anchor, the area)
    let cases = [
        ((10.0, 10.0), Some(left)),
        ((1279.5, 700.0), Some(left)),
        ((1280.0, 700.0), Some(right)),
        ((1300.0, 100.0), Some(left)),
        ((1300.0, 350.0), Some(right)),
        ((-50.0, 1000.0), Some(left)),
        ((5000.0, 5000.0), Some(right)),
    ];
    for ((x, y), expected) in cases {
        assert_eq!(
            super::output_area(Point::new(x, y), areas),
            expected,
            "the anchor at ({x}, {y})"
        );
    }
    assert_eq!(super::output_area(Point::new(0.0, 0.0), []), None);
}

/// An area in the coordinates of a parent at a fractional position keeps to the whole
/// logical pixels inside it.
#[test]
fn the_area_in_a_parents_coordinates_stays_inside_it() {
    let area = Rect::new(
        Point::new(0, 0),
        koke_geom::Size::new(1280, 800).expect("a size"),
    )
    .expect("a rect");
    let cases = [
        ((100.0, 50.0), (-100, -50, 1280, 800)),
        ((100.5, 50.25), (-100, -50, 1279, 799)),
        ((-0.5, 0.0), (1, 0, 1279, 800)),
    ];
    for ((x, y), (ax, ay, w, h)) in cases {
        let target = super::area_from(area, Point::new(x, y));
        assert_eq!(
            (target.loc.x, target.loc.y, target.size.w, target.size.h),
            (ax, ay, w, h),
            "the parent at ({x}, {y})"
        );
    }
}

#[test]
fn a_policy_warp_leaves_a_popup_grab_alone() {
    use koke_policy::contract::{Command, Point};
    let (mut fixture, _client, _, _) = grabbing_menu();
    let before = fixture.state().pointer_location();
    fixture
        .state_mut()
        .apply_commands(vec![Command::WarpCursor(Point { x: 300.0, y: 200.0 })], 6);
    assert_eq!(fixture.state().pointer_location(), before);
    assert!(popup_owns_keyboard(&fixture));
}

#[test]
fn switching_away_from_a_popup_releases_its_grab_before_the_policy_warp() {
    use koke_policy::contract::{Command, GroupDecl, GroupId, Point, PolicyOutputId};

    let (mut fixture, mut client, toplevel) = one_window();
    let parent = crate::app::policy::bridge::policy_window(window(&fixture, 0));
    let output = PolicyOutputId(fixture.output_id().0);
    let show = |n| Command::ActivateGroup {
        output,
        group: GroupId(n),
        transition: None,
    };
    let groups = (1..=2)
        .map(|n| GroupDecl {
            id: GroupId(n),
            name: n.to_string(),
            output: None,
            cell: None,
        })
        .collect();
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            show(1),
            Command::SetGroup {
                id: parent,
                group: Some(GroupId(1)),
            },
        ],
        6,
    );
    let menu = open_grabbing_menu(&mut fixture, &mut client, toplevel);
    assert!(popup_owns_keyboard(&fixture));

    fixture.state_mut().apply_commands(
        vec![show(2), Command::WarpCursor(Point { x: 640.0, y: 400.0 })],
        6,
    );
    fixture.roundtrip(&mut client).unwrap();
    assert_eq!(client.popups_done(), [menu]);
    assert!(!popup_owns_keyboard(&fixture));
    let at = fixture.state().pointer_location();
    assert_eq!((at.x(), at.y()), (640.0, 400.0));
}

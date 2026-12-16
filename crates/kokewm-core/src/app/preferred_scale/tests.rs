// SPDX-License-Identifier: GPL-3.0-or-later
//! What surfaces are told to draw at, against the headless fixture (m2-plan A13 and B3, L2).

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use wayland_client::protocol::wl_output::Transform as WlTransform;

use crate::app::policy::bridge::Effect;
use crate::testkit::client::{
    ClientToplevel, PopupParent, PopupSpec, PreferredScales, ShmContents, TestClient,
};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::wm::ops::WmOp;

/// The wl_output names of a two-output fixture's outputs: the left one and the right one
/// (from x = 1280).
const LEFT: &str = "fixture-1";
const RIGHT: &str = "fixture-2";

/// The frame of a `mode` output at `scale` (a wire value) at the origin, turned by
/// `transform`.
fn frame(mode: (i32, i32), scale: u32, transform: Transform) -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(mode.0, mode.1).expect("a valid size"),
        Scale120::from_wire(scale).expect("a valid scale"),
        transform,
    )
    .expect("a valid frame")
}

/// The fixture's output at `scale`, 1280x800 logical when the scale allows it.
fn at_scale(scale: u32) -> OutputFrame {
    let edge = |logical: i32| logical * i32::try_from(scale).expect("a small scale") / 120;
    frame((edge(1280), edge(800)), scale, Transform::Normal)
}

fn told(
    fractional: Option<u32>,
    buffer_scale: Option<i32>,
    buffer_transform: Option<WlTransform>,
) -> PreferredScales {
    PreferredScales {
        fractional,
        buffer_scale,
        buffer_transform,
    }
}

/// A toplevel with a fractional scale object, mapped (its first configure acknowledged with
/// a buffer).
fn map_fractional(fixture: &mut Fixture, client: &mut TestClient) -> ClientToplevel {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .create_fractional_scale(toplevel)
        .expect("a fractional scale");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
    toplevel
}

/// At scale 1.5 a toplevel is told 180 (in 120ths) and buffer scale 2 before its first
/// configure, so that it draws its first buffer at them.
#[test]
fn a_toplevel_is_told_its_scales_before_its_first_configure() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.change_output(at_scale(180));
    let mut client = fixture.connect().expect("a client");

    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .create_fractional_scale(toplevel)
        .expect("a fractional scale");
    client.commit(toplevel).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(client.is_configured(toplevel));
    assert_eq!(
        client.preferred_scales_at_first_configure(toplevel),
        Some(told(Some(180), Some(2), None)),
        "the normal transform is the protocol's default"
    );
}

/// A popup is told its window's buffer scale before its first configure, so that it draws
/// its first buffer at it (`app::popups`).
#[test]
fn a_popup_is_told_its_buffer_scale_before_its_first_configure() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.change_output(at_scale(180));
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");

    let popup = client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            PopupSpec::at((10, 10), (40, 30)),
        )
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert!(client.is_popup_configured(popup));
    assert_eq!(
        client.popup_preferred_scales_at_first_configure(popup),
        Some(told(None, Some(2), None))
    );
}

/// A toplevel without a fractional scale object is told its buffer scale before its first
/// configure too.
#[test]
fn a_toplevel_without_a_fractional_scale_is_told_its_buffer_scale_first() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.change_output(at_scale(180));
    let mut client = fixture.connect().expect("a client");

    let toplevel = client.create_toplevel().expect("a toplevel");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(
        client.preferred_scales_at_first_configure(toplevel),
        Some(told(None, Some(2), None))
    );
}

/// Every change of the output's scale or transform is told again; at scale 1 the buffer
/// scale is the protocol's default until another one was told.
#[test]
fn the_scales_are_told_again_when_the_output_changes() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_fractional(&mut fixture, &mut client);
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(120), None, None),
        "scale 1"
    );

    fixture.change_output(at_scale(180));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(180), Some(2), None)
    );

    fixture.change_output(at_scale(150));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(150), Some(2), None),
        "1.25 rounds up to 2"
    );

    fixture.change_output(frame((800, 1280), 120, Transform::_90));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(120), Some(1), Some(WlTransform::_90))
    );
}

/// A fractional scale object made after the window was configured is told the scale at
/// once; one made before the initial commit too, before the window is placed.
#[test]
fn a_fractional_scale_object_is_told_the_scale_when_it_is_made() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.change_output(at_scale(180));
    let mut client = fixture.connect().expect("a client");

    let mapped = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client
        .create_fractional_scale(mapped)
        .expect("a fractional scale");
    let unplaced = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .create_fractional_scale(unplaced)
        .expect("a fractional scale");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.preferred_scales(mapped).fractional, Some(180));
    assert_eq!(client.preferred_scales(unplaced).fractional, Some(180));
}

/// A window's subsurfaces are told its scales, and told again when they change.
#[test]
fn subsurfaces_are_told_the_scales_of_their_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.change_output(at_scale(180));
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");

    let subsurface = client
        .create_subsurface(toplevel, (4, 4))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a buffer");
    client.commit(toplevel).expect("the subsurface applies");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.subsurface_preferred_scales(subsurface).buffer_scale,
        Some(2)
    );

    fixture.change_output(at_scale(120));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.subsurface_preferred_scales(subsurface).buffer_scale,
        Some(1)
    );
}

/// Presses the left button at `from` with Mod (Super) held, which starts moving the window
/// there; the button stays down (the move goes on).
fn start_move(fixture: &mut Fixture, client: &mut TestClient, from: (f64, f64)) {
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(from.0, from.1);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Moves the pointer of a move to `x` (y = 10), and lets the client see what follows.
fn drag_to(fixture: &mut Fixture, client: &mut TestClient, x: f64) {
    fixture.pointer_at(x, 10.0);
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Releases the button of a [`start_move`]: the window is dropped where it is.
fn drop_window(fixture: &mut Fixture, client: &mut TestClient) {
    fixture.button(BTN_LEFT, false);
    fixture.roundtrip(client).expect("a roundtrip");
}

/// m2-plan 3.17, B3 (L2): a window the user moves takes the scale of the output that wins
/// as it goes, with the button still down: another output wins once it holds more than 1.5
/// times as much of the window as the window's output does. The 64x48 window starts at the
/// origin, on the left output (1.5); the pointer holds it 10 pixels from its left edge, and
/// the border is at x = 1280.
#[test]
fn a_window_dragged_across_the_border_takes_the_scale_of_the_output_that_wins_as_it_moves() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_fractional(&mut fixture, &mut client);
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(180), Some(2), None)
    );
    start_move(&mut fixture, &mut client, (10.0, 10.0));

    drag_to(&mut fixture, &mut client, 1262.0);
    assert_eq!(client.entered_output_names(toplevel), [LEFT, RIGHT]);
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(180), Some(2), None),
        "at x = 1252: 36 pixels on the right, 1.29 times the 28 on the left"
    );

    drag_to(&mut fixture, &mut client, 1266.0);
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(120), Some(1), None),
        "at x = 1256: 40 pixels on the right, 1.67 times the 24 on the left"
    );

    drag_to(&mut fixture, &mut client, 1254.0);
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(120), Some(1), None),
        "at x = 1244: 36 pixels on the left, 1.29 times the 28 on the right"
    );

    drag_to(&mut fixture, &mut client, 1250.0);
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(180), Some(2), None),
        "at x = 1240: 40 pixels on the left, 1.67 times the 24 on the right"
    );
    drop_window(&mut fixture, &mut client);
}

/// m2-plan 3.17 (L2): a window dragged back and forth across the border by less than the
/// hysteresis is told nothing new, on either side of it: from x = 1242 (38 pixels on the
/// left, 26 on the right) to x = 1254 (the other way round), neither output holds 1.5 times
/// as much of it as the other.
#[test]
fn a_window_dragged_back_and_forth_within_the_hysteresis_keeps_its_scale() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_fractional(&mut fixture, &mut client);
    start_move(&mut fixture, &mut client, (10.0, 10.0));
    drag_to(&mut fixture, &mut client, 1252.0);
    let before = client.scale_events();

    for _ in 0..5 {
        drag_to(&mut fixture, &mut client, 1264.0);
        drag_to(&mut fixture, &mut client, 1252.0);
    }
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(180), Some(2), None),
        "the left output's"
    );
    assert_eq!(client.scale_events(), before, "nothing told on the left");

    drag_to(&mut fixture, &mut client, 1266.0);
    let switched = client.scale_events();
    assert!(switched > before, "the right output won");
    for _ in 0..5 {
        drag_to(&mut fixture, &mut client, 1252.0);
        drag_to(&mut fixture, &mut client, 1264.0);
    }
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(120), Some(1), None),
        "the right output's"
    );
    assert_eq!(client.scale_events(), switched, "nothing told on the right");
    drop_window(&mut fixture, &mut client);
}

/// m2-plan 3.17 (L2): the scale and the outputs a moved window was told on the way are
/// where it is dropped, so the drop tells it nothing more.
#[test]
fn a_drop_tells_a_window_nothing_more_when_its_output_did_not_change() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_fractional(&mut fixture, &mut client);
    start_move(&mut fixture, &mut client, (10.0, 10.0));
    drag_to(&mut fixture, &mut client, 1330.0);
    assert_eq!(client.entered_output_names(toplevel), [RIGHT]);
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(120), Some(1), None),
        "all of it on the right while it moves"
    );
    let (outputs, scales) = (client.output_events(), client.scale_events());

    drop_window(&mut fixture, &mut client);
    assert_eq!(client.output_events(), outputs, "no enter or leave");
    assert_eq!(client.scale_events(), scales, "no scale");
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(120), Some(1), None)
    );
}

/// m2-plan 3.17, B3 (L2): a moved window's subsurfaces and popups take its new scale with
/// it, as it moves.
#[test]
fn a_dragged_windows_subsurfaces_and_popups_take_its_scale_as_it_moves() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_fractional(&mut fixture, &mut client);
    let subsurface = client
        .create_subsurface(toplevel, (4, 4))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(subsurface, ShmContents::Zero)
        .expect("a buffer");
    client.commit(toplevel).expect("the subsurface applies");
    let popup = client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            PopupSpec::at((40, 30), (20, 10)),
        )
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.subsurface_preferred_scales(subsurface).buffer_scale,
        Some(2)
    );
    assert_eq!(client.popup_preferred_scales(popup).buffer_scale, Some(2));

    start_move(&mut fixture, &mut client, (10.0, 10.0));
    drag_to(&mut fixture, &mut client, 1330.0);

    assert_eq!(
        client.subsurface_preferred_scales(subsurface).buffer_scale,
        Some(1)
    );
    assert_eq!(client.subsurface_output_names(subsurface), [RIGHT]);
    assert_eq!(client.popup_preferred_scales(popup).buffer_scale, Some(1));
    assert_eq!(client.popup_output_names(popup), [RIGHT]);
    drop_window(&mut fixture, &mut client);
}

/// A window the policy puts onto the second output is told that output's scale; put back,
/// the first's.
#[test]
fn a_window_placed_on_another_output_is_told_its_scale() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = map_fractional(&mut fixture, &mut client);

    place_only_window(&mut fixture, &mut client, (1400.0, 100.0));
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(120), Some(1), None)
    );

    place_only_window(&mut fixture, &mut client, (100.0, 100.0));
    assert_eq!(
        client.preferred_scales(toplevel),
        told(Some(180), Some(2), None)
    );
}

/// The outputs of [`a_popup_is_told_the_scale_of_its_window_wherever_it_is`]: one at 1 and,
/// right of it, one at 2, both 1280x800 logical.
const ONE_THEN_TWO: [OutputSpec; 2] = [
    OutputSpec {
        mode: (1280, 800),
        scale: 120,
    },
    OutputSpec {
        mode: (2560, 1600),
        scale: 240,
    },
];

/// Places the fixture's only window, at its size, with its corner at `at` (as the policy's
/// `Place` does), and lets its client see what follows.
fn place_only_window(fixture: &mut Fixture, client: &mut TestClient, at: (f64, f64)) {
    let windows = fixture.state().windows();
    let id = windows.iter().map(|(id, _)| id).next().expect("a window");
    let size = windows.world().windows[0].rect.size();
    let rect: Rect<f64, GlobalLogical> = Rect::new(Point::new(at.0, at.1), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    fixture.roundtrip(client).expect("a roundtrip");
}

/// m2-plan B3 (L2): a popup is drawn at the scale of its window (its root), even where most
/// of it is on another output, and follows the window's.
#[test]
fn a_popup_is_told_the_scale_of_its_window_wherever_it_is() {
    let mut fixture = Fixture::with_outputs(&ONE_THEN_TWO).expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    place_only_window(&mut fixture, &mut client, (1290.0, 100.0));

    let popup = client
        .create_popup(
            PopupParent::Toplevel(toplevel),
            PopupSpec::at((-50, 10), (60, 30)),
        )
        .expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.popup_preferred_scales_at_first_configure(popup),
        Some(told(None, Some(2), None)),
        "its window's output, 2, though most of it is on the output at 1"
    );
    client
        .ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("mapped");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.popup_output_names(popup), [LEFT, RIGHT]);
    assert_eq!(client.popup_preferred_scales(popup).buffer_scale, Some(2));

    place_only_window(&mut fixture, &mut client, (100.0, 100.0));
    assert_eq!(
        client.popup_preferred_scales(popup).buffer_scale,
        Some(1),
        "its window went onto the output at 1"
    );
}

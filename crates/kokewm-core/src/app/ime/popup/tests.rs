// SPDX-License-Identifier: GPL-3.0-or-later
//! The input method's popup surfaces against the headless fixture (m2-plan 5, stage 7, I3
//! and I6): placed by the text cursor (of a window's surface or a layer surface's), shown
//! while the input method is active, made again on the same surface as fcitx5 does; on the
//! output it shows on, at that output's scale (told before its first buffer), following its
//! window and its text cursor, paced by its output, in the scene above the panels and under
//! the pointer.

use std::os::unix::net::UnixStream;
use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_time::Clock;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

use crate::app::client::ClientCaps;
use crate::app::clock::MonotonicClock;
use crate::app::focus::{FocusTarget, Hit};
use crate::app::policy::bridge::Effect;
use crate::input::touch::{FingerAction, FingerChange, TouchFrame};
use crate::input::{DeviceId, DeviceInfo, InputEvent};
use crate::testkit::client::{
    ClientInputPopup, ClientSurface, ClientTextInput, ImEvent, LayerSpec, PreferredScales,
    ShmContents, TestClient, TextInputRequest, TouchSaid,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The size of the popups.
const POPUP: (i32, i32) = (100, 40);
/// The wl_output names of a two-output fixture's outputs: the left one at 1.5 (1280x800
/// logical at the origin) and the right one at 1 (from x = 1280).
const LEFT: &str = "fixture-1";
const RIGHT: &str = "fixture-2";
/// A frame of a 60 Hz output.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);

/// A window with a text input enabled with its cursor at (12, 20), 2 x 16, an input method
/// client active for it, and the window's corner on the desktop.
fn typing() -> (
    Fixture,
    TestClient,
    ClientTextInput,
    TestClient,
    Point<i32, GlobalLogical>,
) {
    typing_on(Fixture::new().expect("a fixture"))
}

/// [`typing`] on `fixture`.
fn typing_on(
    mut fixture: Fixture,
) -> (
    Fixture,
    TestClient,
    ClientTextInput,
    TestClient,
    Point<i32, GlobalLogical>,
) {
    let mut app = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut app).expect("a mapped toplevel");
    let text_input = app.text_input().expect("a text input");
    fixture.roundtrip(&mut app).expect("a roundtrip");

    let mut im = input_method(&mut fixture);

    app.text_input_requests(
        text_input,
        &[
            TextInputRequest::Enable,
            TextInputRequest::CursorRectangle {
                x: 12,
                y: 20,
                width: 2,
                height: 16,
            },
            TextInputRequest::Commit,
        ],
    )
    .expect("requests");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    let corner = window_corner(&fixture);
    (fixture, app, text_input, im, corner)
}

/// Where the corner of the only window's geometry is on the desktop.
fn window_corner(fixture: &Fixture) -> Point<i32, GlobalLogical> {
    let corner = fixture.state().scene_snapshot().windows[0].loc;
    Point::new(corner.x() as i32, corner.y() as i32)
}

/// A client with the input method's privilege, and its input method.
fn input_method(fixture: &mut Fixture) -> TestClient {
    let (server_end, client_end) = UnixStream::pair().expect("a socket pair");
    fixture
        .state_mut()
        .insert_client_with(server_end, ClientCaps::INPUT_METHOD)
        .expect("a privileged client");
    let mut im = TestClient::new(client_end).expect("a client");
    fixture.roundtrip(&mut im).expect("a roundtrip");
    fixture.roundtrip(&mut im).expect("a roundtrip");
    im.create_input_method().expect("an input method");
    im
}

fn popup(fixture: &mut Fixture, app: &mut TestClient, im: &mut TestClient) -> ClientInputPopup {
    let popup = im.create_input_popup(POPUP).expect("a popup surface");
    fixture.settle(&mut [app, im]).expect("settled");
    popup
}

/// Where the popups show, by position.
fn shown(fixture: &Fixture) -> Vec<Point<i32, GlobalLogical>> {
    fixture
        .state()
        .input_popups_shown()
        .into_iter()
        .map(|(_, placement)| placement.position)
        .collect()
}

/// The popup goes right below the text cursor, and is told where the cursor is in its own
/// coordinates.
#[test]
fn a_popup_shows_below_the_text_cursor() {
    let (mut fixture, mut app, _ti, mut im, corner) = typing();
    let popup = popup(&mut fixture, &mut app, &mut im);

    assert_eq!(
        shown(&fixture),
        [Point::new(corner.x() + 12, corner.y() + 36)]
    );
    assert_eq!(im.input_popup_rectangles(popup), [[0, -16, 2, 16]]);
}

/// A cursor near the output's bottom edge puts the popup above it.
#[test]
fn a_popup_goes_above_a_cursor_by_the_bottom_edge() {
    let (mut fixture, mut app, ti, mut im, corner) = typing();
    let y = 800 - corner.y() - 20;
    app.text_input_requests(
        ti,
        &[
            TextInputRequest::CursorRectangle {
                x: 12,
                y,
                width: 2,
                height: 16,
            },
            TextInputRequest::Commit,
        ],
    )
    .expect("requests");
    let popup = popup(&mut fixture, &mut app, &mut im);

    assert_eq!(shown(&fixture), [Point::new(corner.x() + 12, 780 - 40)]);
    assert_eq!(im.input_popup_rectangles(popup), [[0, 40, 2, 16]]);
}

/// A popup shows only while the input method is active; shown again, it is told the cursor
/// again.
#[test]
fn a_popup_shows_while_the_input_method_is_active() {
    let (mut fixture, mut app, ti, mut im, _corner) = typing();
    let popup = popup(&mut fixture, &mut app, &mut im);
    assert_eq!(shown(&fixture).len(), 1);

    app.text_input_requests(ti, &[TextInputRequest::Disable, TextInputRequest::Commit])
        .expect("requests");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(shown(&fixture), []);

    app.text_input_requests(
        ti,
        &[
            TextInputRequest::Enable,
            TextInputRequest::CursorRectangle {
                x: 12,
                y: 20,
                width: 2,
                height: 16,
            },
            TextInputRequest::Commit,
        ],
    )
    .expect("requests");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(shown(&fixture).len(), 1);
    assert_eq!(
        im.input_popup_rectangles(popup),
        [[0, -16, 2, 16], [0, -16, 2, 16]]
    );
}

/// fcitx5 makes each of its popups on the same surface: the surface takes the role again,
/// and the popup shows.
#[test]
fn a_popup_can_be_made_again_on_its_surface() {
    let (mut fixture, mut app, _ti, mut im, _corner) = typing();
    let popup = popup(&mut fixture, &mut app, &mut im);
    im.destroy_input_popup(popup);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(shown(&fixture), []);

    im.recreate_input_popup(popup)
        .expect("a popup surface again");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(shown(&fixture).len(), 1);
}

/// The input method's popup of a text input on a layer surface (a launcher on the overlay
/// layer, D1) goes below the text cursor on that surface.
#[test]
fn a_popup_shows_below_the_text_cursor_of_a_layer_launcher() {
    let mut fixture = Fixture::new().expect("a fixture");
    let output = fixture.output_id();
    let mut launcher = fixture.connect().expect("a launcher client");
    let spec = LayerSpec::centered(Layer::Overlay, (200, 100), KeyboardInteractivity::Exclusive);
    let layer = launcher
        .create_layer_surface(&spec)
        .expect("a layer surface");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    launcher
        .ack_layer_and_attach(layer)
        .expect("a drawn launcher");
    let text_input = launcher.text_input().expect("a text input");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    let mut im = input_method(&mut fixture);
    launcher
        .text_input_requests(
            text_input,
            &[
                TextInputRequest::Enable,
                TextInputRequest::CursorRectangle {
                    x: 12,
                    y: 20,
                    width: 2,
                    height: 16,
                },
                TextInputRequest::Commit,
            ],
        )
        .expect("requests");
    fixture
        .settle(&mut [&mut launcher, &mut im])
        .expect("settled");
    let corner = fixture.state_mut().scene_for(output).layers[0].loc;
    let corner: Point<i32, GlobalLogical> = Point::new(corner.x() as i32, corner.y() as i32);

    let popup = popup(&mut fixture, &mut launcher, &mut im);

    assert_eq!(
        shown(&fixture),
        [Point::new(corner.x() + 12, corner.y() + 36)]
    );
    assert_eq!(im.input_popup_rectangles(popup), [[0, -16, 2, 16]]);
}

/// The fixture's only window.
fn only_window(fixture: &Fixture) -> WindowId {
    let windows = fixture.state().windows();
    assert_eq!(windows.len(), 1, "one window");
    windows.iter().map(|(id, _)| id).next().expect("one window")
}

/// Moves the only window's frame to `loc` at its size, as a policy's place command does, and
/// returns where its geometry's corner is then.
fn place(
    fixture: &mut Fixture,
    clients: &mut [&mut TestClient],
    loc: (f64, f64),
) -> Point<i32, GlobalLogical> {
    let id = only_window(fixture);
    let size = fixture.state().windows().world().windows[0].rect.size();
    let rect = Rect::new(Point::new(loc.0, loc.1), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    fixture.settle(clients).expect("settled");
    window_corner(fixture)
}

/// A popup of the input method without a buffer, with a fractional scale object (as fcitx5
/// makes its candidate window: it learns its scale before it draws).
fn bare_popup(
    fixture: &mut Fixture,
    app: &mut TestClient,
    im: &mut TestClient,
) -> ClientInputPopup {
    let popup = im
        .create_input_popup_without_buffer()
        .expect("a popup surface");
    im.create_fractional_scale(popup)
        .expect("a fractional scale");
    fixture.settle(&mut [app, im]).expect("settled");
    popup
}

/// Draws `popup` (white, [`POPUP`] large).
fn draw(fixture: &mut Fixture, app: &mut TestClient, im: &mut TestClient, popup: ClientInputPopup) {
    let contents = ShmContents::White {
        width: POPUP.0,
        height: POPUP.1,
    };
    im.attach_input_popup(popup, contents).expect("a buffer");
    fixture.settle(&mut [app, im]).expect("settled");
}

/// What a surface was told: `wire` / 120, and the buffer scale (none while it is the
/// protocol's default, 1). The fixture's outputs are untransformed.
fn told(wire: u32, buffer_scale: Option<i32>) -> PreferredScales {
    PreferredScales {
        fractional: Some(wire),
        buffer_scale,
        buffer_transform: None,
    }
}

/// m2-plan I6 (L2): the candidate window on the output at 1.5 is on that output and is told
/// its scale (180/120, buffer scale 2); moved with its window onto the output at 1, it leaves
/// the first, enters the second and is told 1. The text cursor stays where it was in it.
#[test]
fn a_candidate_window_is_on_its_output_at_its_scale_at_1_5_and_at_1() {
    let (mut fixture, mut app, _ti, mut im, _corner) =
        typing_on(Fixture::two_outputs().expect("a fixture"));
    let corner = place(&mut fixture, &mut [&mut app, &mut im], (100.0, 100.0));
    let popup = bare_popup(&mut fixture, &mut app, &mut im);
    draw(&mut fixture, &mut app, &mut im, popup);

    assert_eq!(
        shown(&fixture),
        [Point::new(corner.x() + 12, corner.y() + 36)]
    );
    assert_eq!(im.input_popup_output_names(popup), [LEFT]);
    assert_eq!(im.input_popup_preferred_scales(popup), told(180, Some(2)));

    let corner = place(&mut fixture, &mut [&mut app, &mut im], (1400.0, 100.0));

    assert_eq!(
        shown(&fixture),
        [Point::new(corner.x() + 12, corner.y() + 36)]
    );
    assert_eq!(im.input_popup_output_names(popup), [RIGHT]);
    assert_eq!(im.input_popup_preferred_scales(popup), told(120, Some(1)));
    assert_eq!(im.input_popup_rectangles(popup), [[0, -16, 2, 16]]);
}

/// An input popup gets no configure: the candidate window is told the scale of the output
/// with the text cursor as soon as it is made, so that its first buffer is drawn at it (the
/// right output at 1, not the first output's 1.5). Without a buffer it shows nowhere.
#[test]
fn a_candidate_window_is_told_its_scale_before_its_first_buffer() {
    let (mut fixture, mut app, _ti, mut im, _corner) =
        typing_on(Fixture::two_outputs().expect("a fixture"));
    place(&mut fixture, &mut [&mut app, &mut im], (1400.0, 100.0));
    let popup = bare_popup(&mut fixture, &mut app, &mut im);

    assert_eq!(im.input_popup_preferred_scales(popup), told(120, None));
    assert_eq!(shown(&fixture), []);
    assert!(im.input_popup_output_names(popup).is_empty());

    draw(&mut fixture, &mut app, &mut im, popup);
    assert_eq!(im.input_popup_output_names(popup), [RIGHT]);
}

/// The candidate window follows its text cursor: when the window moves (a place command, and
/// the user's Mod-drag) and when the cursor rectangle moves. Each move redraws the outputs,
/// though no surface committed; what the popup is told of the cursor stays (it moved with
/// it).
#[test]
fn a_candidate_window_follows_its_window_and_its_text_cursor() {
    let (mut fixture, mut app, ti, mut im, corner) = typing();
    let popup = popup(&mut fixture, &mut app, &mut im);
    let _taken = fixture.state_mut().take_redraw();

    let at = (f64::from(corner.x()) + 50.0, f64::from(corner.y()) + 30.0);
    let corner = place(&mut fixture, &mut [&mut app, &mut im], at);
    assert_eq!(
        shown(&fixture),
        [Point::new(corner.x() + 12, corner.y() + 36)]
    );

    let grab = (f64::from(corner.x()) + 30.0, f64::from(corner.y()) + 10.0);
    fixture.key(KEY_LEFTMETA, true);
    fixture.pointer_at(grab.0, grab.1);
    fixture.button(BTN_LEFT, true);
    fixture.key(KEY_LEFTMETA, false);
    fixture.pointer_at(grab.0 + 40.0, grab.1 + 20.0);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    let moved = Point::new(corner.x() + 40, corner.y() + 20);
    assert_eq!(window_corner(&fixture), moved, "the drag moves the window");
    assert_eq!(
        shown(&fixture),
        [Point::new(moved.x() + 12, moved.y() + 36)],
        "the popup follows while the window is dragged"
    );
    fixture.button(BTN_LEFT, false);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    let _taken = fixture.state_mut().take_redraw();

    app.text_input_requests(
        ti,
        &[
            TextInputRequest::CursorRectangle {
                x: 40,
                y: 20,
                width: 2,
                height: 16,
            },
            TextInputRequest::Commit,
        ],
    )
    .expect("requests");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(
        shown(&fixture),
        [Point::new(moved.x() + 40, moved.y() + 36)]
    );
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some(),
        "the outputs draw the popup where it went"
    );
    assert_eq!(im.input_popup_rectangles(popup), [[0, -16, 2, 16]]);
}

/// A candidate window that hides (the input method inactive) or whose popup surface goes
/// (its role destroyed, its wl_surface kept for the next one) is on no output, and the
/// outputs draw again; shown again (on the same wl_surface too, as fcitx5 does), it is on
/// its output again.
#[test]
fn a_hidden_candidate_window_is_on_no_output() {
    let (mut fixture, mut app, ti, mut im, _corner) = typing();
    let popup = popup(&mut fixture, &mut app, &mut im);
    assert_eq!(im.input_popup_output_names(popup), ["fixture-1"]);
    let _taken = fixture.state_mut().take_redraw();

    app.text_input_requests(ti, &[TextInputRequest::Disable, TextInputRequest::Commit])
        .expect("requests");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert!(im.input_popup_output_names(popup).is_empty());
    assert!(
        fixture
            .state_mut()
            .take_redraw()
            .iteration_damage()
            .is_some()
    );

    app.text_input_requests(ti, &[TextInputRequest::Enable, TextInputRequest::Commit])
        .expect("requests");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(im.input_popup_output_names(popup), ["fixture-1"]);

    im.destroy_input_popup(popup);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert!(im.input_popup_output_names(popup).is_empty());

    im.recreate_input_popup(popup)
        .expect("a popup surface again");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(im.input_popup_output_names(popup), ["fixture-1"]);
}

/// The pointer over the candidate window is on it: the input method's client gets it
/// (fcitx5 takes clicks on its candidates). A click there leaves the keyboard on the window
/// and the input method active.
#[test]
fn the_pointer_goes_to_a_candidate_window_and_a_click_keeps_the_keyboard() {
    let (mut fixture, mut app, _ti, mut im, _corner) = typing();
    let popup = popup(&mut fixture, &mut app, &mut im);
    let [at] = shown(&fixture)[..] else {
        panic!("one popup shows");
    };
    let (x, y) = (f64::from(at.x()) + 10.0, f64::from(at.y()) + 10.0);
    let focus = app.keyboard_focus();
    assert!(focus.is_some(), "the window has the keyboard");
    let _events = im.take_input_method_events();

    assert!(matches!(
        fixture.state().hit(Point::new(x, y)),
        Some(Hit::Surface {
            target: FocusTarget::ImePopup(_),
            ..
        })
    ));
    fixture.pointer_at(x, y);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(im.pointer_focus(), Some(ClientSurface::InputPopup(popup)));

    fixture.click(x, y);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(app.keyboard_focus(), focus);
    assert!(
        !im.take_input_method_events().contains(&ImEvent::Deactivate),
        "the input method stays active"
    );
    assert_eq!(shown(&fixture), [at]);
}

/// I6 note: a candidate window that shows under a pointer that does not move takes it (a
/// click on a candidate without a motion goes to the input method), and gives it back to
/// the window when it hides.
#[test]
fn a_candidate_window_that_shows_under_a_still_pointer_takes_it() {
    let (mut fixture, mut app, ti, mut im, corner) = typing();
    // Where the popup will show: right below the text cursor.
    let (x, y) = (
        f64::from(corner.x() + 12) + 10.0,
        f64::from(corner.y() + 36) + 10.0,
    );
    fixture.pointer_at(x, y);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    let under = app.pointer_focus();
    assert!(under.is_some(), "the pointer is on the window");

    let popup = popup(&mut fixture, &mut app, &mut im);
    assert_eq!(shown(&fixture).len(), 1);
    assert_eq!(im.pointer_focus(), Some(ClientSurface::InputPopup(popup)));
    assert_eq!(app.pointer_focus(), None);

    app.text_input_requests(ti, &[TextInputRequest::Disable, TextInputRequest::Commit])
        .expect("requests");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(shown(&fixture), []);
    assert_eq!(app.pointer_focus(), under, "back on the window");
    assert_eq!(im.pointer_focus(), None);
}

/// The candidate window is drawn above the panels of the overlay layer (a launcher's
/// candidates show over the launcher): the pointer there is on it, not on the launcher.
#[test]
fn a_candidate_window_is_above_an_overlay_launcher() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut launcher = fixture.connect().expect("a launcher client");
    let spec = LayerSpec::centered(Layer::Overlay, (200, 100), KeyboardInteractivity::Exclusive);
    let layer = launcher
        .create_layer_surface(&spec)
        .expect("a layer surface");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    launcher
        .ack_layer_and_attach(layer)
        .expect("a drawn launcher");
    let text_input = launcher.text_input().expect("a text input");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    let mut im = input_method(&mut fixture);
    launcher
        .text_input_requests(
            text_input,
            &[
                TextInputRequest::Enable,
                TextInputRequest::CursorRectangle {
                    x: 12,
                    y: 20,
                    width: 2,
                    height: 16,
                },
                TextInputRequest::Commit,
            ],
        )
        .expect("requests");
    fixture
        .settle(&mut [&mut launcher, &mut im])
        .expect("settled");
    let popup = popup(&mut fixture, &mut launcher, &mut im);
    let [at] = shown(&fixture)[..] else {
        panic!("one popup shows");
    };
    // Inside the launcher (200 x 100 from where the popup's 40 rows start, 36 below its top).
    let inside = Point::new(f64::from(at.x()) + 5.0, f64::from(at.y()) + 5.0);

    let Some(Hit::Surface { target, .. }) = fixture.state().hit(inside) else {
        panic!("something is hit");
    };
    assert!(matches!(target, FocusTarget::ImePopup(_)), "{target:?}");
    let output = fixture.output_id();
    assert_eq!(fixture.state_mut().scene_for(output).ime_popups.len(), 1);
    assert_eq!(im.input_popup_output_names(popup), ["fixture-1"]);
}

/// The candidate window's frame callbacks are answered by the frames of the output it shows
/// on, not by the other output's.
#[test]
fn a_candidate_window_is_paced_by_its_output() {
    let (mut fixture, mut app, _ti, mut im, _corner) =
        typing_on(Fixture::two_outputs().expect("a fixture"));
    let [left, right] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    place(&mut fixture, &mut [&mut app, &mut im], (1400.0, 100.0));
    let popup = popup(&mut fixture, &mut app, &mut im);
    im.request_input_popup_frame(popup)
        .expect("a frame request");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    let now = MonotonicClock.now();

    fixture
        .state_mut()
        .send_frame_callbacks(left, now, Some(FRAME_60));
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(
        im.input_popup_frames_done(popup),
        0,
        "not the left output's"
    );

    fixture
        .state_mut()
        .send_frame_callbacks(right, now, Some(FRAME_60));
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    assert_eq!(im.input_popup_frames_done(popup), 1, "the right output's");
}

/// The output of the candidate window changes its scale: the candidate window is told the new
/// one; the scene of each output has the popups that show on it.
#[test]
fn a_candidate_window_is_told_its_outputs_new_scale() {
    let (mut fixture, mut app, _ti, mut im, _corner) = typing();
    let popup = bare_popup(&mut fixture, &mut app, &mut im);
    draw(&mut fixture, &mut app, &mut im, popup);
    assert_eq!(im.input_popup_preferred_scales(popup), told(120, None));
    let id = fixture.output_id();
    assert_eq!(fixture.state_mut().scene_for(id).ime_popups.len(), 1);

    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::new(2560, 1600).expect("a size"),
        Scale120::from_wire(240).expect("a scale"),
        Transform::Normal,
    )
    .expect("a frame");
    fixture.change_output(frame);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");

    assert_eq!(im.input_popup_preferred_scales(popup), told(240, Some(2)));
    assert_eq!(im.input_popup_output_names(popup), ["fixture-1"]);
}

/// A launcher on the overlay layer with its text input enabled and the cursor rectangle
/// `cursor` (`[x, y, width, height]`, a client's numbers), an input method client active
/// for it with a popup surface.
fn launcher_typing_at(fixture: &mut Fixture, cursor: [i32; 4]) -> (TestClient, TestClient) {
    let mut launcher = fixture.connect().expect("a launcher client");
    let spec = LayerSpec::centered(Layer::Overlay, (200, 100), KeyboardInteractivity::Exclusive);
    let layer = launcher
        .create_layer_surface(&spec)
        .expect("a layer surface");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    launcher
        .ack_layer_and_attach(layer)
        .expect("a drawn launcher");
    let text_input = launcher.text_input().expect("a text input");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    let mut im = input_method(fixture);
    let [x, y, width, height] = cursor;
    launcher
        .text_input_requests(
            text_input,
            &[
                TextInputRequest::Enable,
                TextInputRequest::CursorRectangle {
                    x,
                    y,
                    width,
                    height,
                },
                TextInputRequest::Commit,
            ],
        )
        .expect("requests");
    fixture
        .settle(&mut [&mut launcher, &mut im])
        .expect("settled");
    let _popup = popup(fixture, &mut launcher, &mut im);
    (launcher, im)
}

/// A cursor rectangle at the far end of i32 on a surface away from the desktop's origin (a
/// client's numbers) is beyond the desktop's coordinates: kokeWM does not overflow placing
/// the popup by it, and shows none.
#[test]
fn a_cursor_beyond_the_desktop_coordinates_shows_no_popup() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut launcher, mut im) = launcher_typing_at(&mut fixture, [i32::MAX - 1, 20, 1, 16]);

    assert_eq!(shown(&fixture), []);
    fixture
        .settle(&mut [&mut launcher, &mut im])
        .expect("kokeWM goes on");
}

/// A cursor rectangle at i32's lower end, of a window left of the output it shows on (the
/// output moved right): the popup shows at the output's left edge, right of the window, and
/// is told the cursor's place as far as an i32 holds it, without overflowing.
#[test]
fn a_cursor_far_left_of_its_popup_is_told_as_far_as_an_i32_holds() {
    let (mut fixture, mut app, ti, mut im, corner) = typing();
    let output = fixture.output_id();
    let frame = fixture
        .state()
        .output_frame(output)
        .expect("the output's frame");
    let right = corner.x() + 100;
    let moved = koke_geom::OutputFrame::new(
        Point::new(right, 0),
        frame.mode_size(),
        frame.scale(),
        frame.transform(),
    )
    .expect("a frame");
    fixture.state_mut().output_changed(output, moved);
    app.text_input_requests(
        ti,
        &[
            TextInputRequest::CursorRectangle {
                x: i32::MIN,
                y: 20,
                width: 1,
                height: 16,
            },
            TextInputRequest::Commit,
        ],
    )
    .expect("requests");
    let popup = popup(&mut fixture, &mut app, &mut im);

    let at = shown(&fixture);
    assert_eq!(at.len(), 1);
    assert_eq!(at[0].x(), right, "at the output's left edge");
    let told = im.input_popup_rectangles(popup);
    assert_eq!(told.last().map(|rect| rect[0]), Some(i32::MIN));
    fixture
        .settle(&mut [&mut app, &mut im])
        .expect("kokeWM goes on");
}

/// A finger on a popup is told to the input method, not to the window below.
#[test]
fn a_finger_on_a_popup_is_the_input_methods() {
    let (mut fixture, mut app, _ti, mut im, _) = typing();
    let popup = popup(&mut fixture, &mut app, &mut im);
    let panel = DeviceInfo {
        touch: true,
        ..DeviceInfo::new(DeviceId(5), "a panel")
    };
    fixture.inject(InputEvent::DeviceAdded(panel));
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");
    im.take_touch().expect("the fingers");
    app.take_touch().expect("the fingers");
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");

    let corner = shown(&fixture)[0];
    let mut time_us = 1_000_000;
    let mut finger = |fixture: &mut Fixture, action| {
        time_us += 1_000;
        fixture.inject(InputEvent::Touch(TouchFrame {
            screen: DeviceId(5),
            changes: vec![FingerChange { slot: 0, action }],
            time_us,
        }));
    };
    let place = [
        f64::from(corner.x() + 10) / 1280.0,
        f64::from(corner.y() + 5) / 800.0,
    ];
    finger(&mut fixture, FingerAction::Down(place));
    finger(&mut fixture, FingerAction::Up);
    fixture.settle(&mut [&mut app, &mut im]).expect("settled");

    let said = im.take_touch_events();
    let [
        TouchSaid::Down(id, on, x, y),
        TouchSaid::Frame,
        TouchSaid::Up(up),
        TouchSaid::Frame,
    ] = said[..]
    else {
        panic!("a finger on the popup: {said:?}");
    };
    assert_eq!(on, Some(ClientSurface::InputPopup(popup)));
    assert_eq!((id, x.round(), y.round()), (up, 10.0, 5.0));
    assert!(app.take_touch_events().is_empty());
}

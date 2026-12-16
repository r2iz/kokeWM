// SPDX-License-Identifier: GPL-3.0-or-later
//! The layer shell against the headless fixture (m2-plan 3.28, D1): the rounding of the
//! layer maps, the exclusive zones and what keeps out of them, the keyboard, the order of
//! drawing and hitting, the popups of panels, the scale and pacing of each output (the
//! presentation feedback and fifo barriers too), and the outputs that go.
//!
//! The fixture's outputs: `fixture-1` is 1920x1200 at 1.5 (1280x800 logical) at the
//! origin, `fixture-2` 1280x800 at 1 right of it.

use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_time::MonoTime;
use proptest::prelude::*;
use smithay::backend::renderer::element::Element;
use smithay::desktop::layer_map_for_output;
use smithay::output::{Output, PhysicalProperties, Subpixel};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;
use smithay::utils::Rectangle;
use wayland_protocols::xdg::shell::client::xdg_positioner::{
    Anchor as PopupAnchor, ConstraintAdjustment, Gravity,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    Anchor, KeyboardInteractivity,
};

use crate::app::census_keys::LAYERS;
use crate::app::presentation::{FrameId, Redraw, Shown};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::input::OutputId;
use crate::output::render_state::show_frame;
use crate::testkit::client::{
    ClientLayerSurface, ClientSurface, FeedbackEvent, LayerSpec, PopupParent, PopupSpec,
    PresentedFeedback, ShmContents, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::KEY_A;
use crate::testkit::recording::RecordingRenderer;

const LEFT: &str = "fixture-1";
const RIGHT: &str = "fixture-2";

/// A frame of a 60 Hz output.
const FRAME_60: Duration = Duration::from_nanos(16_666_667);

fn outputs(fixture: &Fixture) -> [OutputId; 2] {
    let ids = fixture.output_ids();
    [ids[0], ids[1]]
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect<i32, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

fn usable(fixture: &Fixture, id: OutputId) -> Rect<i32, GlobalLogical> {
    fixture.state().outputs.get(id).expect("the output").usable
}

/// Creates `spec`'s layer surface, answers its configure and draws it.
fn mapped(fixture: &mut Fixture, client: &mut TestClient, spec: &LayerSpec) -> ClientLayerSurface {
    let layer = client.create_layer_surface(spec).expect("a layer surface");
    fixture.roundtrip(client).expect("a roundtrip");
    client.ack_layer_and_attach(layer).expect("a drawn layer");
    fixture.roundtrip(client).expect("a roundtrip");
    layer
}

fn keyboard_on(client: &TestClient) -> Option<ClientSurface> {
    client.keyboard_focus()
}

/// The usable area an empty layer map leaves of an output shown in `frame` (at the global
/// origin), as the state computes it.
fn usable_of_empty_map(frame: &OutputFrame) -> Rect<i32, GlobalLogical> {
    let output = Output::new(
        "rounding".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: String::new(),
            model: String::new(),
            serial_number: String::new(),
        },
    );
    show_frame(&output, frame);
    let zone = {
        let mut map = layer_map_for_output(&output);
        map.arrange();
        map.non_exclusive_zone()
    };
    super::usable_area(frame, zone)
}

fn frame_of(w: i32, h: i32, wire: u32, transform: Transform) -> OutputFrame {
    OutputFrame::new(
        Point::new(0, 0),
        Size::new(w, h).expect("a size"),
        Scale120::from_wire(wire).expect("a scale"),
        transform,
    )
    .expect("a frame")
}

proptest! {
    /// m2-plan 3.28: Smithay's layer map takes an output's logical size from the mode over
    /// the scale, rounded half away from zero as kokeWM does (ADR-012), but in floats: an
    /// output without panels leaves windows all of its logical rectangle, or (at the few
    /// scales whose float turns an exact half pixel down) all but a logical pixel at its
    /// right or bottom edge; never more than the output.
    #[test]
    fn an_empty_layer_map_leaves_the_logical_rectangle_of_the_output(
        w in 1..=8192_i32,
        h in 1..=8192_i32,
        wire in prop_oneof![120..=480_u32, Just(368_u32)],
        transform in 0..8_usize,
    ) {
        let transform = [
            Transform::Normal,
            Transform::_90,
            Transform::_180,
            Transform::_270,
            Transform::Flipped,
            Transform::Flipped90,
            Transform::Flipped180,
            Transform::Flipped270,
        ][transform];
        let frame = frame_of(w, h, wire, transform);
        let output = frame.logical_rect();

        let usable = usable_of_empty_map(&frame);

        prop_assert_eq!(usable.origin(), output.origin());
        prop_assert!(usable.right() <= output.right() && usable.bottom() <= output.bottom());
        prop_assert!(output.right() - usable.right() <= 1);
        prop_assert!(output.bottom() - usable.bottom() <= 1);
        if wire != 368 {
            prop_assert_eq!(usable, output);
        }
    }
}

/// The one scale between 1 and 4 where the float disagrees: 23 pixels at 368/120 are 7.5
/// logical pixels, 8 to kokeWM and 7 to Smithay's float; the usable area keeps inside the
/// output.
#[test]
fn where_the_float_rounds_the_other_way_the_usable_area_stays_inside() {
    let frame = frame_of(23, 46, 368, Transform::Normal);
    assert_eq!(frame.logical_rect(), rect(0, 0, 8, 15));

    assert_eq!(usable_of_empty_map(&frame), rect(0, 0, 7, 15));
}

/// A panel is configured as wide as its output and reserves its edge of it: windows keep
/// to the rest. A change of the output's mode configures it again.
#[test]
fn a_panel_spans_its_output_and_reserves_its_edge() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = outputs(&fixture);
    let mut client = fixture.connect().expect("a client");

    let panel = client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30).on(RIGHT))
        .expect("a panel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.layer_sizes(panel), [(1280, 30)]);
    client.ack_layer_and_attach(panel).expect("a drawn panel");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(usable(&fixture, right), rect(1280, 30, 1280, 770));
    assert_eq!(
        usable(&fixture, left),
        rect(0, 0, 1280, 800),
        "the other output"
    );
    assert_eq!(client.layer_output_names(panel), [RIGHT]);
    assert_eq!(fixture.census().count(LAYERS), 1);

    let wider = OutputFrame::new(
        Point::new(1280, 0),
        Size::new(1920, 1080).expect("a size"),
        Scale120::ONE,
        Transform::Normal,
    )
    .expect("a frame");
    fixture.change_output_of(right, wider);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.layer_sizes(panel), [(1280, 30), (1920, 30)]);
    assert_eq!(usable(&fixture, right), rect(1280, 30, 1920, 1050));

    client.destroy_layer_surface(panel).expect("destroyed");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(usable(&fixture, right), rect(1280, 0, 1920, 1080));
    assert_eq!(fixture.census().count(LAYERS), 0);
}

/// m2-plan O2b (design 6.8): a change of its output's scale configures a panel again at the
/// output's new logical width, tells it the new scale, and its zone moves the usable area
/// with the output.
#[test]
fn a_scale_change_configures_a_panel_again_at_the_new_scale() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = outputs(&fixture);
    let mut client = fixture.connect().expect("a client");
    let panel = client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30).on(LEFT))
        .expect("a panel");
    client
        .create_layer_fractional_scale(panel)
        .expect("a fractional scale");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_layer_and_attach(panel).expect("a drawn panel");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.layer_sizes(panel), [(1280, 30)]);

    let frame = |x, mode: (i32, i32), wire| {
        OutputFrame::new(
            Point::new(x, 0),
            Size::new(mode.0, mode.1).expect("a size"),
            Scale120::from_wire(wire).expect("a scale"),
            Transform::Normal,
        )
        .expect("a frame")
    };
    fixture.change_outputs(&[
        (left, frame(0, (1920, 1200), 240)),
        (right, frame(960, (1280, 800), 120)),
    ]);
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(client.layer_sizes(panel), [(1280, 30), (960, 30)]);
    let told = client.layer_preferred_scales(panel);
    assert_eq!((told.fractional, told.buffer_scale), (Some(240), Some(2)));
    assert_eq!(usable(&fixture, left), rect(0, 30, 960, 570));
    assert_eq!(usable(&fixture, right), rect(960, 0, 1280, 800));
}

/// The exclusive zones add up, each with the margin on its edge; a surface whose zone is
/// -1 (a wallpaper) spans the whole output whatever the others reserve.
#[test]
fn exclusive_zones_add_up_with_their_margins() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, _] = outputs(&fixture);
    let mut client = fixture.connect().expect("a client");

    mapped(
        &mut fixture,
        &mut client,
        &LayerSpec::top_panel(Layer::Top, 30).on(LEFT),
    );
    let dock = LayerSpec {
        size: (50, 0),
        anchor: Anchor::Left | Anchor::Top | Anchor::Bottom,
        exclusive_zone: 50,
        margin: (0, 0, 0, 10),
        ..LayerSpec::top_panel(Layer::Bottom, 0).on(LEFT)
    };
    let dock = mapped(&mut fixture, &mut client, &dock);
    let wallpaper = LayerSpec {
        size: (0, 0),
        anchor: Anchor::all(),
        exclusive_zone: -1,
        ..LayerSpec::top_panel(Layer::Background, 0).on(LEFT)
    };
    let wallpaper = mapped(&mut fixture, &mut client, &wallpaper);

    assert_eq!(usable(&fixture, left), rect(60, 30, 1220, 770));
    assert_eq!(client.layer_sizes(dock), [(50, 770)]);
    assert_eq!(client.layer_sizes(wallpaper), [(1280, 800)]);
}

/// New windows go to the usable area's corner, and a maximized window fills the usable
/// area: when a panel goes, it fills the output again.
#[test]
fn windows_keep_out_of_the_reserved_edges() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut shell = fixture.connect().expect("a panel client");
    let panel = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(LEFT),
    );
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let id = fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .next()
        .expect("the window");
    assert_eq!(
        fixture.state().windows().rect(id).map(|r| r.origin()),
        Some(Point::new(0.0, 30.0)),
        "the usable area's corner"
    );

    client.set_maximized(toplevel).expect("maximize");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let configure = client.last_configure(toplevel).expect("a configure");
    assert!(configure.maximized);
    assert_eq!(configure.size, (1280, 770));

    shell.destroy_layer_surface(panel).expect("destroyed");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.last_configure(toplevel).map(|c| c.size),
        Some((1280, 800)),
        "the whole output again"
    );
}

/// m2-plan 3.15: a launcher on the overlay or top layer that takes the keyboard exclusively
/// holds it while it is mapped: the keys go there, a click on a window does not take them
/// away, and the window gets them back when the launcher unmaps or goes.
#[test]
fn an_exclusive_launcher_holds_the_keyboard_while_it_is_mapped() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    assert_eq!(
        keyboard_on(&client),
        Some(ClientSurface::Toplevel(toplevel))
    );
    let mut launcher = fixture.connect().expect("a launcher client");
    let spec = LayerSpec::centered(Layer::Overlay, (200, 100), KeyboardInteractivity::Exclusive);

    let layer = launcher.create_layer_surface(&spec).expect("a launcher");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard_on(&client),
        Some(ClientSurface::Toplevel(toplevel)),
        "not before it maps"
    );
    launcher
        .ack_layer_and_attach(layer)
        .expect("a drawn launcher");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(keyboard_on(&launcher), Some(ClientSurface::Layer(layer)));
    assert_eq!(keyboard_on(&client), None);

    fixture.click(10.0, 10.0);
    fixture.key_combo(&[KEY_A]);
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(keyboard_on(&launcher), Some(ClientSurface::Layer(layer)));
    assert_eq!(launcher.keys(), [(KEY_A, true), (KEY_A, false)]);
    assert!(client.keys().is_empty());

    launcher.unmap_layer(layer).expect("unmapped");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard_on(&client),
        Some(ClientSurface::Toplevel(toplevel))
    );

    assert!(
        !launcher.is_layer_configured(layer),
        "no configure answers the unmapping"
    );
    launcher
        .commit_layer_spec(layer, &spec)
        .expect("a new initial commit");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    launcher.ack_layer_and_attach(layer).expect("drawn again");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    assert_eq!(keyboard_on(&launcher), Some(ClientSurface::Layer(layer)));

    launcher.destroy_layer_surface(layer).expect("destroyed");
    fixture.roundtrip(&mut launcher).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard_on(&client),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

/// The protocol's exclusive keyboard is for the top and overlay layers; on the bottom
/// layer it is the user's to give, like on_demand.
#[test]
fn an_exclusive_surface_on_the_bottom_layer_takes_the_keyboard_only_when_clicked() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let mut widget = fixture.connect().expect("a widget client");
    let spec = LayerSpec::centered(Layer::Bottom, (200, 100), KeyboardInteractivity::Exclusive);
    let layer = mapped(&mut fixture, &mut widget, &spec);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard_on(&client),
        Some(ClientSurface::Toplevel(toplevel))
    );

    fixture.click(640.0, 400.0);
    fixture.roundtrip(&mut widget).expect("a roundtrip");
    assert_eq!(keyboard_on(&widget), Some(ClientSurface::Layer(layer)));
}

/// A surface that takes the keyboard on demand gets it as it maps on the top layer and
/// when it is clicked; a click on a window, or a window the policy focuses, takes it back.
/// A panel that takes no keys gets none when clicked.
#[test]
fn an_on_demand_surface_has_the_keyboard_until_a_window_takes_it() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let mut shell = fixture.connect().expect("a shell client");
    let panel = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(RIGHT),
    );
    let spec = LayerSpec::centered(Layer::Top, (200, 100), KeyboardInteractivity::OnDemand);
    let widget = mapped(&mut fixture, &mut shell, &spec.on(LEFT));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(keyboard_on(&shell), Some(ClientSurface::Layer(widget)));

    fixture.click(20.0, 40.0);
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        keyboard_on(&client),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert_eq!(keyboard_on(&shell), None);

    fixture.click(640.0, 400.0);
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(keyboard_on(&shell), Some(ClientSurface::Layer(widget)));

    fixture.click(1900.0, 10.0);
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(
        keyboard_on(&shell),
        Some(ClientSurface::Layer(widget)),
        "the panel takes no keys"
    );
    assert_eq!(shell.pointer_focus(), Some(ClientSurface::Layer(panel)));

    let second = fixture.map_toplevel(&mut client).expect("another toplevel");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(keyboard_on(&client), Some(ClientSurface::Toplevel(second)));
    assert_eq!(keyboard_on(&shell), None);
}

/// m2-plan 3.16: each output draws the overlay layer, the top layer, the windows, the
/// bottom layer and the background, in that order.
#[test]
fn an_output_draws_the_layers_around_the_windows() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [_, right] = outputs(&fixture);
    let mut shell = fixture.connect().expect("a shell client");
    let none = KeyboardInteractivity::None;
    let wallpaper = LayerSpec {
        size: (0, 0),
        anchor: Anchor::all(),
        exclusive_zone: -1,
        ..LayerSpec::top_panel(Layer::Background, 0).on(RIGHT)
    };
    mapped(&mut fixture, &mut shell, &wallpaper);
    mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::centered(Layer::Bottom, (300, 300), none).on(RIGHT),
    );
    mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(RIGHT),
    );
    mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::centered(Layer::Overlay, (100, 100), none).on(RIGHT),
    );
    fixture.pointer_at(2500.0, 700.0);
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");

    let scene = fixture.state_mut().scene_for(right);
    let frame = fixture.state().output_frame(right).expect("the frame");
    let placed = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .expect("the elements");

    assert!(placed.unplaced.is_empty(), "{:?}", placed.unplaced);
    let drawn: Vec<Rectangle<i32, smithay::utils::Physical>> = placed
        .elements
        .iter()
        .filter(|e| e.client_buffers().next().is_some())
        .map(|e| e.geometry(1.0.into()))
        .collect();
    let at = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
    assert_eq!(
        drawn,
        [
            at(590, 365, 100, 100),
            at(0, 0, 1280, 30),
            at(0, 30, 64, 48),
            at(490, 265, 300, 300),
            at(0, 0, 1280, 800),
        ],
        "overlay, top, the window, bottom, background"
    );
}

/// The pointer is on the frontmost thing under it, by the same order.
#[test]
fn the_pointer_hits_the_layers_in_their_order() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut shell = fixture.connect().expect("a shell client");
    let none = KeyboardInteractivity::None;
    let wallpaper = LayerSpec {
        size: (0, 0),
        anchor: Anchor::all(),
        exclusive_zone: -1,
        ..LayerSpec::top_panel(Layer::Background, 0).on(LEFT)
    };
    let wallpaper = mapped(&mut fixture, &mut shell, &wallpaper);
    let panel = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(LEFT),
    );
    let overlay = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::centered(Layer::Overlay, (100, 100), none).on(LEFT),
    );
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");

    let mut on = |fixture: &mut Fixture, x, y| {
        fixture.pointer_at(x, y);
        fixture.roundtrip(&mut shell).expect("a roundtrip");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        (shell.pointer_focus(), client.pointer_focus())
    };
    assert_eq!(
        on(&mut fixture, 100.0, 10.0).0,
        Some(ClientSurface::Layer(panel))
    );
    assert_eq!(
        on(&mut fixture, 10.0, 40.0).1,
        Some(ClientSurface::Toplevel(toplevel)),
        "the window, in front of the wallpaper"
    );
    assert_eq!(
        on(&mut fixture, 300.0, 300.0).0,
        Some(ClientSurface::Layer(wallpaper))
    );
    assert_eq!(
        on(&mut fixture, 640.0, 400.0).0,
        Some(ClientSurface::Layer(overlay))
    );
}

/// A panel's popup is placed on its output (the whole of it: the panel is in the area it
/// reserves) and drawn with the panel; with a grab, it takes the keyboard from the window
/// until a press elsewhere dismisses it.
#[test]
fn a_panels_popup_stays_on_its_output_and_grabs_the_keyboard() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [_, right] = outputs(&fixture);
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let mut shell = fixture.connect().expect("a panel client");
    let panel = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(RIGHT),
    );
    fixture.click(2500.0, 10.0);
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(shell.pointer_focus(), Some(ClientSurface::Layer(panel)));

    let spec = PopupSpec {
        size: (200, 100),
        anchor_rect: [1200, 0, 20, 30],
        anchor: PopupAnchor::BottomLeft,
        gravity: Gravity::BottomRight,
        adjust: ConstraintAdjustment::SlideX,
        offset: (0, 0),
        reactive: false,
    };
    let popup = shell
        .create_popup(PopupParent::Layer(panel), spec)
        .expect("a popup");
    shell.grab_popup(popup).expect("a grab");
    shell.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    let configure = shell.popup_configure(popup).expect("a configure");
    assert_eq!(configure.at, (1080, 30), "slid back onto its output");
    shell
        .ack_popup_and_attach(popup, ShmContents::Zero)
        .expect("a drawn popup");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    assert_eq!(shell.popup_output_names(popup), [RIGHT]);
    assert_eq!(keyboard_on(&shell), Some(ClientSurface::Popup(popup)));
    assert_eq!(keyboard_on(&client), None);
    let scene = fixture.state_mut().scene_for(right);
    let frame = fixture.state().output_frame(right).expect("the frame");
    let placed = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .expect("the elements");
    let drawn: Vec<_> = placed
        .elements
        .iter()
        .filter(|e| e.client_buffers().next().is_some())
        .map(|e| e.geometry(1.0.into()))
        .collect();
    assert_eq!(
        drawn[..2],
        [
            Rectangle::new((1080, 30).into(), (64, 48).into()),
            Rectangle::from_size((1280, 30).into())
        ],
        "the popup in front of its panel"
    );

    fixture.click(600.0, 600.0);
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(shell.popups_done(), [popup]);
    assert_eq!(
        keyboard_on(&client),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

/// A layer surface is told the scale of its own output, before its first configure and
/// when its fractional scale comes after; its output's frames answer its frame callbacks.
#[test]
fn a_layer_surface_draws_at_and_is_paced_by_its_output() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [_, right] = outputs(&fixture);
    let mut shell = fixture.connect().expect("a shell client");
    let on_left = shell
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30).on(LEFT))
        .expect("a panel");
    let on_right = shell
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30).on(RIGHT))
        .expect("a panel");
    shell
        .create_layer_fractional_scale(on_right)
        .expect("a fractional scale");
    fixture.roundtrip(&mut shell).expect("a roundtrip");

    let told = |shell: &TestClient, layer| {
        let scales = shell.layer_preferred_scales(layer);
        (scales.fractional, scales.buffer_scale)
    };
    assert_eq!(told(&shell, on_left), (None, Some(2)));
    assert_eq!(
        told(&shell, on_right),
        (Some(120), None),
        "its own output's, not the first's (buffer scale 1 is the default)"
    );

    shell.ack_layer_and_attach(on_right).expect("drawn");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    fixture.state_mut().take_redraw();
    shell
        .request_layer_frame(on_right)
        .expect("a frame request");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(
        fixture
            .state_mut()
            .take_redraw()
            .frame_callbacks
            .into_iter()
            .collect::<Vec<_>>(),
        [right]
    );
    let now = MonoTime::ORIGIN
        .checked_add(std::time::Duration::from_secs(10))
        .expect("a time");
    fixture.state_mut().send_frame_callbacks(right, now, None);
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(shell.layer_frames_done(on_right), 1);
}

/// When an output goes, the layer surfaces on it its clients named are closed; those
/// whose output kokeWM chose go to another output.
#[test]
fn an_output_that_goes_closes_its_layers_or_moves_them() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = outputs(&fixture);
    let mut shell = fixture.connect().expect("a shell client");
    let named = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(RIGHT),
    );
    fixture.pointer_at(2000.0, 400.0);
    let chosen = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 20),
    );
    assert_eq!(
        shell.layer_output_names(chosen),
        [RIGHT],
        "the pointer's output"
    );
    assert_eq!(usable(&fixture, right), rect(1280, 50, 1280, 750));
    assert_eq!(usable(&fixture, left), rect(0, 0, 1280, 800));

    fixture.remove_output(right);
    fixture.roundtrip(&mut shell).expect("a roundtrip");

    assert!(shell.is_layer_closed(named));
    assert!(!shell.is_layer_closed(chosen));
    assert_eq!(shell.layer_output_names(chosen), [LEFT]);
    assert_eq!(shell.layer_preferred_scales(chosen).buffer_scale, Some(2));
    assert_eq!(usable(&fixture, left), rect(0, 20, 1280, 780));
    let scene = fixture.state_mut().scene_for(left);
    assert_eq!(scene.layers.len(), 1, "the closed one is drawn nowhere");

    shell.destroy_layer_surface(named).expect("destroyed");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(fixture.census().count(LAYERS), 1);
}

/// The layer surfaces of a client that goes leave nothing behind: no reserved edge, no
/// hold on the keyboard, nothing drawn.
#[test]
fn a_client_that_goes_takes_its_layers_along() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, _] = outputs(&fixture);
    let mut shell = fixture.connect().expect("a shell client");
    mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(LEFT),
    );
    let launcher = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::centered(Layer::Overlay, (10, 10), KeyboardInteractivity::Exclusive),
    );
    assert_eq!(keyboard_on(&shell), Some(ClientSurface::Layer(launcher)));
    assert_eq!(fixture.census().count(LAYERS), 2);

    fixture.disconnect(shell).expect("gone");

    assert_eq!(fixture.census().count(LAYERS), 0);
    assert_eq!(usable(&fixture, left), rect(0, 0, 1280, 800));
    assert!(fixture.state_mut().scene_for(left).layers.is_empty());
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    assert_eq!(
        keyboard_on(&client),
        Some(ClientSurface::Toplevel(toplevel))
    );
}

/// m2-plan 3.16: a fullscreen window in front of the other windows on its output is drawn
/// and hit above the top layer (a panel does not cover a video); once another window is
/// raised in front of it there, it goes back among the windows, under the panel.
#[test]
fn a_fullscreen_window_in_front_covers_the_top_layer() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [_, right] = outputs(&fixture);
    let mut shell = fixture.connect().expect("a shell client");
    let panel = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(RIGHT),
    );
    fixture.pointer_at(2500.0, 700.0);
    let mut client = fixture.connect().expect("a client");
    let video = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client.set_fullscreen(video).expect("fullscreen");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let size = client.last_configure(video).expect("a configure").size;
    assert_eq!(size, (1280, 800), "the whole output");
    client
        .ack_configure_and_attach_shm(
            video,
            ShmContents::White {
                width: 1280,
                height: 800,
            },
        )
        .expect("a fullscreen buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let drawn = |fixture: &mut Fixture| {
        let scene = fixture.state_mut().scene_for(right);
        let frame = fixture.state().output_frame(right).expect("the frame");
        output_elements(
            &mut RecordingRenderer::new(),
            &scene,
            &frame,
            &mut OverlayCache::new(),
        )
        .expect("the elements")
        .elements
        .iter()
        .filter(|e| e.client_buffers().next().is_some())
        .map(|e| e.geometry(1.0.into()))
        .collect::<Vec<_>>()
    };
    let video_rect = Rectangle::from_size((1280, 800).into());
    let panel_rect = Rectangle::from_size((1280, 30).into());
    assert_eq!(drawn(&mut fixture), [video_rect, panel_rect]);
    fixture.pointer_at(2500.0, 10.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.pointer_focus(), Some(ClientSurface::Toplevel(video)));

    fixture.map_toplevel(&mut client).expect("another toplevel");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(
        drawn(&mut fixture),
        [
            panel_rect,
            Rectangle::new((0, 30).into(), (64, 48).into()),
            video_rect
        ]
    );
    fixture.pointer_at(2500.0, 11.0);
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(shell.pointer_focus(), Some(ClientSurface::Layer(panel)));
}

/// An overlay in front of a fullscreen window, drawn again whole each time its output answers
/// its frame callback (an animated overlay; the headless A/B's load, J-2193): it is drawn in
/// front of the window, each redraw is damage its output shows first (`t_client_commit=`),
/// and its output's frames answer it.
#[test]
fn an_overlay_redrawn_in_front_of_a_fullscreen_window_is_its_outputs_damage() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = outputs(&fixture);
    fixture.pointer_at(2500.0, 700.0);
    let mut client = fixture.connect().expect("a client");
    let video = fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    client.set_fullscreen(video).expect("fullscreen");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(
            video,
            ShmContents::White {
                width: 1280,
                height: 800,
            },
        )
        .expect("a fullscreen buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let mut shell = fixture.connect().expect("a shell client");
    let overlay = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::osd((640, 400)).on(RIGHT),
    );

    let scene = fixture.state_mut().scene_for(right);
    let frame = fixture.state().output_frame(right).expect("the frame");
    let drawn: Vec<_> = output_elements(
        &mut RecordingRenderer::new(),
        &scene,
        &frame,
        &mut OverlayCache::new(),
    )
    .expect("the elements")
    .elements
    .iter()
    .filter(|e| e.client_buffers().next().is_some())
    .map(|e| e.geometry(1.0.into()))
    .collect();
    assert_eq!(
        drawn,
        [
            Rectangle::new((320, 200).into(), (640, 400).into()),
            Rectangle::from_size((1280, 800).into())
        ],
        "the overlay in front of the fullscreen window"
    );

    // An output's frame looks at what paces the layer surfaces (as each frame of a running
    // output does): a commit of the overlay before any frame of its output would find no
    // pacer (`paced_output`) and be no commit its output shows first (J-2196).
    fixture
        .state_mut()
        .send_frame_callbacks(right, MonoTime::ORIGIN, None);
    for n in 1..=3 {
        fixture.state_mut().take_redraw();
        for output in [left, right] {
            fixture.state_mut().take_client_commit(output);
        }
        shell
            .redraw_layer(overlay)
            .expect("the overlay drawn again");
        fixture.roundtrip(&mut shell).expect("a roundtrip");
        let redraw = fixture.state_mut().take_redraw();
        assert!(redraw.iteration_damage().is_some(), "redraw {n} is damage");
        assert_eq!(
            [left, right].map(|output| fixture.state_mut().take_client_commit(output).is_some()),
            [false, true],
            "redraw {n} is a commit its output shows first"
        );
        assert_eq!(
            redraw.frame_callbacks.into_iter().collect::<Vec<_>>(),
            [right],
            "its output answers redraw {n}"
        );
        let now = MonoTime::ORIGIN
            .checked_add(Duration::from_secs(10 + n))
            .expect("a time");
        fixture.state_mut().send_frame_callbacks(right, now, None);
        fixture.roundtrip(&mut shell).expect("a roundtrip");
        assert_eq!(
            shell.layer_frames_done(overlay),
            usize::try_from(n).unwrap()
        );
    }
}

/// A panel's popup is drawn for its panel's output: a fractional scale made for it before
/// anything was told to it gets that output's scale, not the first output's, and so does
/// its first configure (B3 with D1).
#[test]
fn a_panels_popup_is_told_its_panels_output_scale_from_the_start() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut shell = fixture.connect().expect("a panel client");
    let panel = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(RIGHT),
    );
    let popup = shell
        .create_popup(
            PopupParent::Layer(panel),
            PopupSpec::at((10, 30), (100, 50)),
        )
        .expect("a popup");
    shell
        .create_fractional_scale(popup)
        .expect("a fractional scale");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(
        shell.popup_preferred_scales(popup).fractional,
        Some(120),
        "the right output's 1, not the first output's 1.5"
    );

    shell.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert!(shell.is_popup_configured(popup));
    assert_eq!(shell.popup_preferred_scales(popup).fractional, Some(120));
    assert_eq!(shell.popup_preferred_scales(popup).buffer_scale, None);
}

/// A layer surface's content is timed by its own output, as a window's is by the window's
/// (D1 with F2 and F3): its presentation feedback goes with the frame that output submits,
/// and a fifo barrier it set holds its next commit until that output's frame after the
/// redraw that latched the barrier. Another output's redraws and frames do neither.
#[test]
fn a_layer_surfaces_feedback_and_fifo_follow_its_output() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [left, right] = outputs(&fixture);
    let mut shell = fixture.connect().expect("a shell client");
    let panel = mapped(
        &mut fixture,
        &mut shell,
        &LayerSpec::top_panel(Layer::Top, 30).on(RIGHT),
    );
    shell.create_fifo(panel).expect("a fifo");
    let reserved = rect(1280, 30, 1280, 770);
    assert_eq!(usable(&fixture, right), reserved);
    let t = MonoTime::ORIGIN
        .checked_add(Duration::from_secs(10))
        .expect("a time");

    let feedback = shell
        .request_presentation_feedback(panel)
        .expect("a feedback");
    shell.fifo(panel, true, false).expect("a barrier");
    shell.commit_layer(panel).expect("a commit");
    shell
        .set_layer_exclusive_zone(panel, 0)
        .expect("no reserved edge");
    shell.fifo(panel, false, true).expect("a wait");
    shell.commit_layer(panel).expect("a commit");
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(usable(&fixture, right), reserved, "held by the barrier");

    let state = fixture.state_mut();
    assert!(!state.output_redrawn(left, Redraw::Submitted(FrameId(1))));
    state.frame_shown(left, FrameId(1), Shown::vblank(t, FRAME_60, 10, true));
    state.send_frame_callbacks(left, t, Some(FRAME_60));
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(shell.feedback_event(feedback), None);
    assert_eq!(usable(&fixture, right), reserved, "still held");

    assert!(
        fixture
            .state_mut()
            .output_redrawn(right, Redraw::Submitted(FrameId(2))),
        "the barrier waits for the right output's next frame"
    );
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(usable(&fixture, right), reserved, "not at the redraw");

    let flip = t.checked_add(FRAME_60).expect("a time");
    let state = fixture.state_mut();
    state.frame_shown(right, FrameId(2), Shown::vblank(flip, FRAME_60, 20, true));
    state.send_frame_callbacks(right, flip, Some(FRAME_60));
    fixture.roundtrip(&mut shell).expect("a roundtrip");
    assert_eq!(
        shell.feedback_event(feedback),
        Some(&FeedbackEvent::Presented(PresentedFeedback {
            time: flip.since_origin(),
            refresh: FRAME_60,
            seq: 20,
            flags: (Kind::Vsync | Kind::HwClock | Kind::HwCompletion).bits(),
            outputs: vec![RIGHT.into()],
        }))
    );
    assert_eq!(
        usable(&fixture, right),
        rect(1280, 0, 1280, 800),
        "the held commit applied at the right output's frame"
    );
}

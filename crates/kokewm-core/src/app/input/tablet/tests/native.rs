// SPDX-License-Identifier: GPL-3.0-or-later
//! What a client that takes tablets is told: the tablets, their tools and everything a tool
//! does on its surfaces.

use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
use koke_policy::contract::{CursorDecl, CursorLive, CursorLook, WindowMatch};
use koke_time::Clock as _;
use smithay::input::pointer::{CursorIcon, CursorImageStatus};

use super::*;
use crate::app::clock::MonotonicClock;
use crate::app::cursor::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
use crate::testkit::client::{ClientSurface, CursorShape, ToolCapability, ToolType};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::input_codes::{BTN_STYLUS, BTN_STYLUS2, KEY_LEFTMETA};

fn on(window: ClientToplevel) -> ToolSaid {
    ToolSaid::ProximityIn(Some(ClientSurface::Toplevel(window)), 0)
}

/// The cursor kokeWM draws, if it is a shape.
fn shape(f: &Fixture) -> Option<CursorIcon> {
    match f.state().cursor_shown() {
        CursorImageStatus::Named(shape) => Some(shape),
        _ => None,
    }
}

#[test]
fn a_stroke_reaches_the_client_with_every_axis_and_the_pointer_nobody() {
    let (mut f, mut client, window) = with_tablet();
    let mut pen = Hand::pen();
    pen.axes = ToolAxes {
        pressure: Some(0.0),
        distance: Some(1.0),
        tilt: Some([10.0, -20.0]),
        rotation: Some(90.0),
        slider: Some(-1.0),
    };
    pen.comes(&mut f, 10.0, 20.0);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(
        said,
        [
            on(window),
            ToolSaid::Pressure(0),
            ToolSaid::Distance(65535),
            ToolSaid::Tilt(10.0, -20.0),
            ToolSaid::Rotation(90.0),
            ToolSaid::Slider(-65535),
            ToolSaid::Motion(10.0, 20.0),
            ToolSaid::Frame,
        ]
    );
    assert_eq!(pointer, [], "not even an enter");
    assert_eq!(f.state().pointer_location(), Point::new(10.0, 20.0));

    pen.axes.distance = Some(0.0);
    pen.tip(&mut f, true);
    pen.axes.pressure = Some(1.0);
    pen.moves(&mut f, 12.0, 20.0);
    pen.tip(&mut f, false);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(
        said,
        [
            ToolSaid::Pressure(32767),
            ToolSaid::Distance(0),
            ToolSaid::Down,
            ToolSaid::Frame,
            ToolSaid::Motion(12.0, 20.0),
            ToolSaid::Pressure(65535),
            ToolSaid::Frame,
            // Smithay says that nothing is pressed again, for the clients that need it.
            ToolSaid::Pressure(0),
            ToolSaid::Pressure(0),
            ToolSaid::Up,
            ToolSaid::Motion(12.0, 20.0),
            ToolSaid::Frame,
        ]
    );
    assert_eq!(pointer, [], "no press of the pointer");

    pen.goes(&mut f);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(said, [ToolSaid::ProximityOut, ToolSaid::Frame]);
    assert_eq!(
        pointer,
        [SeatEvent::PointerEnter {
            surface: Some(window),
            x: 12.0,
            y: 20.0,
        }],
        "the pointer is where the pen was"
    );
}

#[test]
fn the_buttons_and_the_wheel_go_by_their_own_codes() {
    let (mut f, mut client, _) = with_tablet();
    let mut brush = Hand::new(TABLET, tool(TabletToolType::Airbrush, 5));
    brush.comes(&mut f, 10.0, 20.0);
    told(&mut f, &mut client);
    brush.button(&mut f, BTN_STYLUS, true);
    brush.button(&mut f, BTN_STYLUS2, true);
    brush.button(&mut f, BTN_STYLUS, false);
    brush.button(&mut f, BTN_STYLUS2, false);
    brush.wheel = (-15.0, -1);
    brush.does(&mut f, ToolAction::Axis);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(
        said,
        [
            ToolSaid::Button(BTN_STYLUS, true),
            ToolSaid::Frame,
            ToolSaid::Button(BTN_STYLUS2, true),
            ToolSaid::Frame,
            ToolSaid::Button(BTN_STYLUS, false),
            ToolSaid::Frame,
            ToolSaid::Button(BTN_STYLUS2, false),
            ToolSaid::Frame,
            ToolSaid::Wheel(-15.0, -1),
            ToolSaid::Frame,
        ]
    );
    assert_eq!(pointer, []);
}

#[test]
fn a_wheel_with_the_keys_that_zoom_is_kokewms() {
    let (mut f, mut client, _) = with_tablet();
    let mut brush = Hand::new(TABLET, tool(TabletToolType::Airbrush, 5));
    brush.comes(&mut f, 10.0, 20.0);
    told(&mut f, &mut client);
    f.key(KEY_LEFTMETA, true);
    brush.wheel = (-15.0, -1);
    brush.does(&mut f, ToolAction::Axis);
    f.key(KEY_LEFTMETA, false);
    let (said, pointer) = told(&mut f, &mut client);
    let turned = |said: &[ToolSaid]| said.iter().any(|s| matches!(s, ToolSaid::Wheel(..)));
    assert!(!turned(&said), "{said:?}");
    assert_eq!(pointer, []);
    brush.wheel = (-15.0, -1);
    brush.does(&mut f, ToolAction::Axis);
    assert!(turned(&told(&mut f, &mut client).0));
}

#[test]
fn a_client_is_told_of_the_tablets_and_of_each_tool_once_it_is_used() {
    let mut f = Fixture::new().expect("a fixture");
    let info = TabletInfo {
        size_mm: Some([224.0, 148.0]),
        usb_id: Some((0x056a, 0x0357)),
        syspath: Some("/sys/devices/a/tablet".into()),
        display: false,
    };
    plug(&mut f, TABLET, "a tablet", info);
    let mut client = f.connect().expect("a client");
    client.take_tablets().expect("the tablets");
    let window = f.map_toplevel(&mut client).expect("a window");
    f.roundtrip(&mut client).expect("a roundtrip");
    let tablets = client.tablets();
    assert_eq!(tablets.len(), 1);
    assert_eq!(tablets[0].name, "a tablet");
    assert_eq!(tablets[0].id, Some((0x056a, 0x0357)), "the vendor first");
    assert_eq!(tablets[0].path.as_deref(), Some("/sys/devices/a/tablet"));
    assert_eq!(client.tools(), []);

    let mut pen = Hand::pen();
    let mut eraser = Hand::new(TABLET, tool(TabletToolType::Eraser, 0xabcd_0000_1234));
    eraser.tool.capabilities = TabletToolCapabilities::PRESSURE | TabletToolCapabilities::TILT;
    pen.comes(&mut f, 10.0, 20.0);
    pen.goes(&mut f);
    eraser.axes.distance = None;
    eraser.axes.rotation = None;
    eraser.axes.slider = None;
    eraser.comes(&mut f, 10.0, 20.0);
    eraser.goes(&mut f);
    pen.comes(&mut f, 10.0, 20.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    let tools = client.tools();
    assert_eq!(tools.len(), 2, "the pen is known when it comes back");
    assert_eq!(tools[0].kind, Some(ToolType::Pen));
    assert_eq!(tools[0].serial, Some(0xabcd_0000_1234));
    assert_eq!(tools[0].capabilities.len(), 6);
    assert_eq!(tools[1].kind, Some(ToolType::Eraser));
    assert_eq!(
        tools[1].serial,
        Some(0xabcd_0000_1234),
        "the pen's other end"
    );
    assert_eq!(
        tools[1].capabilities,
        [ToolCapability::Pressure, ToolCapability::Tilt]
    );
    let entered: Vec<_> = client
        .take_tool_events()
        .into_iter()
        .filter(|(_, said)| *said == on(window))
        .map(|(tool, _)| tool.0)
        .collect();
    assert_eq!(entered, [0, 1, 0]);
    assert_eq!(client.pads(), 0);

    // A client that comes later is told of them all.
    let mut late = f.connect().expect("a client");
    late.take_tablets().expect("the tablets");
    f.roundtrip(&mut late).expect("a roundtrip");
    assert_eq!((late.tablets().len(), late.tools().len()), (1, 2));
}

#[test]
fn a_tablet_that_goes_takes_its_tools_and_a_tool_of_two_stays() {
    let (mut f, mut client, window) = with_tablet();
    let other = DeviceId(8);
    plug(&mut f, other, "another", TabletInfo::default());
    let mut both = Hand::pen();
    let mut one = Hand::new(TABLET, tool(TabletToolType::Brush, 99));
    one.comes(&mut f, 10.0, 20.0);
    one.goes(&mut f);
    both.comes(&mut f, 10.0, 20.0);
    both.tip(&mut f, true);
    // It is lifted from one tablet and is on the other at once.
    both.tablet = other;
    both.moves(&mut f, 11.0, 20.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    let events = client.take_tool_events();
    let said: Vec<_> = events
        .iter()
        .filter(|(t, _)| t.0 == 1)
        .map(|e| e.1)
        .collect();
    let up = said.iter().position(|s| *s == ToolSaid::Up).expect("up");
    let out = said.iter().position(|s| *s == ToolSaid::ProximityOut);
    let again = ToolSaid::ProximityIn(Some(ClientSurface::Toplevel(window)), 1);
    let entered = said.iter().position(|s| *s == again);
    assert!(Some(up) < out && out < entered, "{said:?}");

    unplug(&mut f, TABLET);
    f.roundtrip(&mut client).expect("a roundtrip");
    let gone: Vec<_> = client.tools().iter().map(|tool| tool.removed).collect();
    assert_eq!(gone, [true, false], "the brush was used on that one only");
    let gone: Vec<_> = client.tablets().iter().map(|t| t.removed).collect();
    assert_eq!(gone, [true, false]);

    // It goes under the pen's tip.
    both.tip(&mut f, true);
    client.take_tool_events();
    unplug(&mut f, other);
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Up) && said.contains(&ToolSaid::ProximityOut));
    assert!(client.tools().iter().all(|tool| tool.removed));
    assert!(client.tablets().iter().all(|tablet| tablet.removed));
    assert!(f.state().input.buttons().is_empty(), "nothing stays down");

    // It comes back as new, with its pen.
    plug(&mut f, other, "another", TabletInfo::default());
    both.comes(&mut f, 10.0, 20.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!((client.tablets().len(), client.tools().len()), (3, 3));
}

#[test]
fn tablets_alike_in_every_way_are_one_until_both_are_gone() {
    let (mut f, mut client, _) = with_tablet();
    plug(&mut f, DeviceId(8), "a tablet", TabletInfo::default());
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.tablets().len(), 1);
    unplug(&mut f, TABLET);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(!client.tablets()[0].removed);
    unplug(&mut f, DeviceId(8));
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.tablets()[0].removed);
}

#[test]
fn tools_without_a_serial_are_one_on_each_tablet() {
    let (mut f, mut client, _) = with_tablet();
    let other = DeviceId(8);
    plug(&mut f, other, "another", TabletInfo::default());
    let mut nameless = tool(TabletToolType::Pen, 0);
    nameless.capabilities = TabletToolCapabilities::PRESSURE;
    let mut here = Hand::new(TABLET, nameless.clone());
    let mut there = Hand::new(other, nameless);
    here.comes(&mut f, 10.0, 20.0);
    there.comes(&mut f, 20.0, 20.0);
    here.moves(&mut f, 11.0, 20.0);
    there.moves(&mut f, 21.0, 20.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    let tools = client.tools();
    assert_eq!(tools.len(), 2, "each keeps its own proximity");
    for tool in &tools {
        assert_eq!(tool.capabilities, [ToolCapability::Pressure]);
        assert_eq!(tool.serial, Some(0));
    }
    let outs = client
        .take_tool_events()
        .iter()
        .filter(|(_, said)| *said == ToolSaid::ProximityOut)
        .count();
    assert_eq!(outs, 0);
}

#[test]
fn the_surface_touched_keeps_the_stroke_and_the_next_one_gets_the_next() {
    let (mut f, mut client, _) = with_tablet();
    let right = f.map_toplevel(&mut client).expect("a window");
    f.roundtrip(&mut client).expect("a roundtrip");
    let ids = window_ids(&f);
    place_window(&mut f, ids[1], 100.0, 0.0);
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 20.0);
    pen.tip(&mut f, true);
    told(&mut f, &mut client);
    pen.moves(&mut f, 110.0, 20.0);
    pen.moves(&mut f, 700.0, 500.0);
    let (said, _) = told(&mut f, &mut client);
    assert_eq!(
        said,
        [
            ToolSaid::Motion(110.0, 20.0),
            ToolSaid::Frame,
            ToolSaid::Motion(700.0, 500.0),
            ToolSaid::Frame,
        ]
    );
    pen.moves(&mut f, 110.0, 20.0);
    told(&mut f, &mut client);
    pen.tip(&mut f, false);
    let (said, pointer) = told(&mut f, &mut client);
    let up = said.iter().position(|s| *s == ToolSaid::Up).expect("up");
    let out = said.iter().position(|s| *s == ToolSaid::ProximityOut);
    let next = said.iter().position(|s| *s == on(right));
    assert!(Some(up) < out && out < next, "{said:?}");
    assert_eq!(pointer, []);
}

#[test]
fn a_surface_that_moves_under_a_still_tool_says_where_it_is() {
    let (mut f, mut client, window) = with_tablet();
    let ids = window_ids(&f);
    let mut pen = Hand::pen();
    pen.comes(&mut f, 40.0, 40.0);
    told(&mut f, &mut client);
    place_window(&mut f, ids[0], 10.0, 0.0);
    let (said, _) = told(&mut f, &mut client);
    assert_eq!(said, [ToolSaid::Motion(30.0, 40.0), ToolSaid::Frame]);
    place_window(&mut f, ids[0], 500.0, 0.0);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(said, [ToolSaid::ProximityOut, ToolSaid::Frame]);
    assert_eq!(pointer, [], "nobody is there");
    place_window(&mut f, ids[0], 0.0, 0.0);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(said[0], on(window));
    assert_eq!(pointer, []);

    // Under the tip as well.
    pen.tip(&mut f, true);
    told(&mut f, &mut client);
    place_window(&mut f, ids[0], 20.0, 20.0);
    let (said, _) = told(&mut f, &mut client);
    assert_eq!(said, [ToolSaid::Motion(20.0, 20.0), ToolSaid::Frame]);
}

#[test]
fn a_touch_focuses_and_raises_as_a_click() {
    let (mut f, mut client, back) = with_tablet();
    let front = f.map_toplevel(&mut client).expect("a window");
    f.roundtrip(&mut client).expect("a roundtrip");
    let ids = window_ids(&f);
    assert!(client.is_activated(front));
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_activated(front), "not by hovering");
    pen.tip(&mut f, true);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(client.is_activated(back));
    assert_eq!(f.state().windows().world().stack[0], ids[0], "raised");
    assert_eq!(
        f.state().input.buttons(),
        [0x110],
        "the tip is the left one"
    );
    pen.tip(&mut f, false);
    assert_eq!(f.state().input.buttons(), [] as [u32; 0]);
}

#[test]
fn the_tools_cursor_shows_while_its_client_has_it() {
    let (mut f, mut client, _) = with_tablet();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 20.0);
    assert_eq!(shape(&f), Some(CursorIcon::Default));
    f.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_tool_cursor_shape(FIRST, CursorShape::Crosshair)
        .expect("a shape");
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(shape(&f), Some(CursorIcon::Crosshair));

    client
        .set_tool_cursor_surface(FIRST, (16, 16), (8, 8))
        .expect("a surface");
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(matches!(
        f.state().cursor_shown(),
        CursorImageStatus::Surface(_)
    ));
    assert_eq!(
        client.cursor_output_names().expect("a cursor"),
        ["fixture-1"]
    );
    f.state_mut().take_redraw();
    client
        .set_tool_cursor_hotspot(FIRST, (2, 2))
        .expect("a hotspot");
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(f.state().redraw_pending(), "the same surface elsewhere");
    client.hide_tool_cursor(FIRST).expect("no cursor");
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(matches!(
        f.state().cursor_shown(),
        CursorImageStatus::Hidden
    ));
    assert!(client.cursor_output_names().expect("a cursor").is_empty());

    // Off the client's surface kokeWM's own shows, and a mouse shows the pointer's.
    pen.moves(&mut f, 600.0, 400.0);
    assert_eq!(shape(&f), Some(CursorIcon::Default));
    pen.moves(&mut f, 10.0, 20.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_tool_cursor_shape(FIRST, CursorShape::Crosshair)
        .expect("a shape");
    f.roundtrip(&mut client).expect("a roundtrip");
    f.pointer_at(20.0, 20.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(shape(&f), Some(CursorIcon::Default));
    client.set_cursor_shape(CursorShape::Text).expect("a shape");
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(shape(&f), Some(CursorIcon::Text));
    pen.moves(&mut f, 11.0, 20.0);
    assert_eq!(shape(&f), Some(CursorIcon::Crosshair));
}

#[test]
fn a_client_that_takes_the_tablets_later_gets_the_tool_from_then_on() {
    let (mut f, mut client, window) = without_support();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 20.0);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(said, []);
    assert_eq!(pointer.len(), 1, "{pointer:?}");
    client.take_tablets().expect("the tablets");
    f.roundtrip(&mut client).expect("a roundtrip");
    pen.moves(&mut f, 11.0, 20.0);
    let (said, pointer) = told(&mut f, &mut client);
    assert_eq!(said[0], on(window));
    assert_eq!(
        pointer,
        [SeatEvent::PointerLeave {
            surface: Some(window)
        }]
    );
}

#[test]
fn a_thousand_samples_are_a_thousand_frames_and_the_axes_alone_draw_nothing() {
    let (mut f, mut client, _) = with_tablet();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 20.0);
    pen.tip(&mut f, true);
    told(&mut f, &mut client);
    f.state_mut().take_redraw();
    for i in 0..1000 {
        pen.axes.pressure = Some(0.1 + f64::from(i) / 2000.0);
        pen.does(&mut f, ToolAction::Axis);
    }
    assert!(!f.state().redraw_pending(), "nothing on the screen changed");
    let (said, pointer) = told(&mut f, &mut client);
    let frames = said.iter().filter(|s| **s == ToolSaid::Frame).count();
    assert_eq!((frames, said.len()), (1000, 2000));
    assert_eq!(pointer, []);

    // The same sample again is no event at all.
    pen.does(&mut f, ToolAction::Axis);
    assert_eq!(told(&mut f, &mut client).0, []);
}

#[test]
fn a_cursor_surface_of_the_tool_survives_a_mouse_in_between() {
    let (mut f, mut client, window) = with_tablet();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    client
        .set_tool_cursor_surface(FIRST, (8, 8), (1, 1))
        .expect("a cursor");
    f.roundtrip(&mut client).expect("a roundtrip");
    let is_surface =
        |f: &Fixture| matches!(f.state().cursor_shown(), CursorImageStatus::Surface(_));
    assert!(is_surface(&f));
    f.pointer_at(20.0, 20.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(!is_surface(&f), "the pointer's own");
    assert_eq!(client.pointer_focus(), Some(window.into()));
    pen.moves(&mut f, 12.0, 10.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(is_surface(&f));
    assert_eq!(client.pointer_focus(), None);

    // What it asks for its pointer, which is nowhere, waits for nothing.
    pen.tip(&mut f, true);
    f.roundtrip(&mut client).expect("a roundtrip");
    client.set_cursor_shape(CursorShape::Wait).expect("a shape");
    f.roundtrip(&mut client).expect("a roundtrip");
    assert!(is_surface(&f));
    pen.moves(&mut f, 600.0, 400.0);
    pen.tip(&mut f, false);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(shape(&f), Some(CursorIcon::Default), "on the desktop");
}

/// The policy's cursor for windows stays on the window a stroke is on, though the pointer is
/// on none meanwhile.
#[test]
fn a_live_cursor_of_the_policy_shows_through_a_stroke() {
    let (mut f, _client, _) = with_tablet();
    f.state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let root = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(16.0)),
            height: Some(UiLength::Px(16.0)),
            fill: Some(UiFill::Solid(0xFF00_00FF)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let (root, _) = koke_policy::ui::check::cursor_tree(root, true).expect("a tree");
    let cursor = CursorDecl {
        look: CursorLook::Tree(Box::new(root)),
        hotspot: koke_policy::contract::Point { x: 0.0, y: 0.0 },
        scope: CursorScope::Windows(WindowMatch {
            app_id: String::new(),
            roles: Vec::new(),
        }),
        form: CursorForm::Replace,
        brightness: 1.0,
        live: Some(CursorLive { buttons: 0 }),
    };
    let cursor = CursorDeclaration::of(CursorId(1), &cursor).expect("a look");
    (f.state_mut().declare_policy_cursor(cursor)).expect("declared");
    let shows = |f: &mut Fixture| {
        let (id, now) = (f.output_id(), MonotonicClock.now());
        f.state_mut().scene_at(id, now).cursor_decoration.is_some()
    };
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 20.0);
    assert!(shows(&mut f));
    pen.tip(&mut f, true);
    assert!(shows(&mut f));
    pen.moves(&mut f, 30.0, 40.0);
    assert!(shows(&mut f), "during the stroke");
    pen.tip(&mut f, false);
    assert!(shows(&mut f));
}

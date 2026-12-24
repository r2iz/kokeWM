// SPDX-License-Identifier: GPL-3.0-or-later
//! Tablets and tools that do what they should not, and what goes away in the middle of a
//! stroke.

use super::*;
use crate::config::parse;
use crate::testkit::client::ShmContents;
use crate::testkit::input_codes::{BTN_LEFT, BTN_STYLUS};

/// Nothing is held and no tool is anywhere, for the pointer and the clients.
fn assert_at_rest(f: &Fixture) {
    let state = f.state();
    assert!(state.input.buttons().is_empty());
    assert!(!state.input.tablets.touches());
    assert!(!state.seat.pointer.is_grabbed());
}

#[test]
fn a_tool_that_does_not_come_near_first_works_from_its_first_event() {
    let firsts = [
        ToolAction::Axis,
        ToolAction::Tip(true),
        ToolAction::Button(BTN_STYLUS, true),
    ];
    for first in firsts {
        let (mut f, mut client, window) = with_tablet();
        let mut pen = Hand::pen();
        pen.aims(10.0, 10.0).does(&mut f, first);
        let (said, _) = told(&mut f, &mut client);
        assert_eq!(
            said[0],
            ToolSaid::ProximityIn(Some(window.into()), 0),
            "{first:?}"
        );
        let down = said.contains(&ToolSaid::Down);
        assert_eq!(down, first == ToolAction::Tip(true));
        pen.goes(&mut f);
        let (said, _) = told(&mut f, &mut client);
        assert!(said.contains(&ToolSaid::ProximityOut));
        assert_at_rest(&f);
    }
}

#[test]
fn what_goes_up_without_going_down_and_down_twice_is_nothing() {
    let (mut f, mut client, _) = with_tablet();
    let mut pen = Hand::pen();
    pen.goes(&mut f);
    pen.aims(10.0, 10.0);
    pen.tip(&mut f, false);
    pen.button(&mut f, BTN_STYLUS, false);
    let (said, _) = told(&mut f, &mut client);
    assert!(!said.contains(&ToolSaid::Up));
    assert!(!said.contains(&ToolSaid::Button(BTN_STYLUS, false)));
    pen.tip(&mut f, true);
    pen.tip(&mut f, true);
    pen.does(&mut f, ToolAction::ProximityIn);
    pen.button(&mut f, BTN_STYLUS, true);
    pen.button(&mut f, BTN_STYLUS, true);
    let (said, _) = told(&mut f, &mut client);
    let count = |what: &ToolSaid| said.iter().filter(|said| *said == what).count();
    assert_eq!(count(&ToolSaid::Down), 1);
    assert_eq!(count(&ToolSaid::Button(BTN_STYLUS, true)), 1);
    pen.goes(&mut f);
    pen.goes(&mut f);
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Up));
    assert!(said.contains(&ToolSaid::Button(BTN_STYLUS, false)));
    assert_at_rest(&f);
}

#[test]
fn a_tool_with_no_axis_and_one_that_reports_nonsense_do_no_harm() {
    let (mut f, mut client, _) = with_tablet();
    let bare = TabletToolDescriptor {
        tool_type: TabletToolType::Unknown,
        hardware_serial: 0,
        hardware_id_wacom: 0,
        capabilities: TabletToolCapabilities::empty(),
    };
    let mut bare = Hand::new(TABLET, bare);
    bare.axes = ToolAxes::default();
    bare.comes(&mut f, 10.0, 10.0);
    bare.does(&mut f, ToolAction::Tip(true));
    bare.moves(&mut f, 12.0, 10.0);
    bare.does(&mut f, ToolAction::Tip(false));
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Down) && said.contains(&ToolSaid::Up));
    assert!(said.contains(&ToolSaid::Motion(12.0, 10.0)));
    bare.goes(&mut f);

    let nonsense = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 1e300, -1e300];
    let hands = [TabletToolType::Pen, TabletToolType::Mouse].map(|kind| (kind, nonsense));
    let hands = hands
        .into_iter()
        .flat_map(|(kind, all)| all.map(|n| (kind, n)));
    for (kind, nonsense) in hands {
        let mut pen = Hand::new(TABLET, tool(kind, 77));
        pen.at = [nonsense, 0.01];
        pen.delta = [nonsense, nonsense];
        pen.axes = ToolAxes {
            pressure: Some(nonsense),
            distance: Some(nonsense),
            tilt: Some([nonsense, nonsense]),
            rotation: Some(nonsense),
            slider: Some(nonsense),
        };
        pen.wheel = (nonsense, i32::MAX);
        let actions = [
            ToolAction::ProximityIn,
            ToolAction::Tip(true),
            ToolAction::Axis,
            ToolAction::Tip(false),
            ToolAction::ProximityOut,
        ];
        for action in actions {
            pen.does(&mut f, action);
            let at = f.state().pointer_location();
            let rect = Rect::from_edges(0.0, 0.0, SCREEN.0, SCREEN.1).expect("a rectangle");
            assert!(rect.contains_point(at), "{kind:?} {nonsense}: {at:?}");
        }
    }
    told(&mut f, &mut client);
    assert_at_rest(&f);
}

#[test]
fn nothing_comes_of_a_tablet_kokewm_does_not_know() {
    let (mut f, mut client, _) = with_tablet();
    let mut stray = Hand::new(DeviceId(99), tool(TabletToolType::Pen, 1));
    stray.comes(&mut f, 10.0, 10.0);
    stray.tip(&mut f, true);
    unplug(&mut f, DeviceId(99));
    assert_eq!(told(&mut f, &mut client).0, []);
    assert_at_rest(&f);
}

#[test]
fn a_tablet_pulled_out_during_a_stroke_ends_it() {
    for takes in [true, false] {
        let (mut f, mut client, _) = if takes {
            with_tablet()
        } else {
            without_support()
        };
        let mut pen = Hand::pen();
        pen.comes(&mut f, 10.0, 10.0);
        pen.tip(&mut f, true);
        told(&mut f, &mut client);
        unplug(&mut f, TABLET);
        let (said, pointer) = told(&mut f, &mut client);
        assert_eq!(said.contains(&ToolSaid::Up), takes);
        assert_eq!(said.contains(&ToolSaid::ProximityOut), takes);
        let up = SeatEvent::Button {
            button: BTN_LEFT,
            pressed: false,
        };
        assert_eq!(pointer.contains(&up), !takes, "{pointer:?}");
        assert_at_rest(&f);
        pen.tip(&mut f, false);
        // The same device again, and once more over itself.
        plug(&mut f, TABLET, "a tablet", TabletInfo::default());
        plug(&mut f, TABLET, "a tablet", TabletInfo::default());
        pen.comes(&mut f, 10.0, 10.0);
        pen.tip(&mut f, true);
        let (said, _) = told(&mut f, &mut client);
        assert_eq!(said.contains(&ToolSaid::Down), takes);
        pen.tip(&mut f, false);
        assert_at_rest(&f);
    }
}

#[test]
fn a_client_that_dies_and_a_window_that_goes_end_the_stroke() {
    for dies in [true, false] {
        let (mut f, mut client, window) = with_tablet();
        let first = window_ids(&f)[0];
        let mut below = f.connect().expect("a client");
        below.take_tablets().expect("the tablets");
        f.map_toplevel(&mut below).expect("a window");
        for id in window_ids(&f) {
            place_window(&mut f, id, 0.0, 0.0);
        }
        focus(&mut f, first);
        raise(&mut f, first);
        let mut pen = Hand::pen();
        pen.comes(&mut f, 10.0, 10.0);
        pen.tip(&mut f, true);
        let (said, _) = told(&mut f, &mut client);
        assert!(said.contains(&ToolSaid::Down));
        let other = if dies {
            f.disconnect(client).expect("gone");
            None
        } else {
            client.destroy_toplevel(window).expect("destroyed");
            f.roundtrip(&mut client).expect("a roundtrip");
            Some(client)
        };
        pen.moves(&mut f, 12.0, 10.0);
        pen.moves(&mut f, 14.0, 10.0);
        let (said, pointer) = told(&mut f, &mut below);
        assert_eq!(said, [], "the stroke is not another's");
        assert_eq!(pointer, []);
        pen.button(&mut f, BTN_STYLUS, true);
        pen.button(&mut f, BTN_STYLUS, false);
        pen.tip(&mut f, false);
        assert_at_rest(&f);
        let (_, pointer) = told(&mut f, &mut below);
        assert_eq!(pointer, [], "nor is its end");
        pen.moves(&mut f, 16.0, 10.0);
        let (said, _) = told(&mut f, &mut below);
        assert!(said.contains(&ToolSaid::Motion(16.0, 10.0)), "{said:?}");
        drop(other);
    }
}

/// A pen touches a client's window by a button that is no pointer's (and by its tip, if
/// `tip`), the client dies, and the window of the client returned is below.
fn lost_stroke(tip: bool) -> (Fixture, Hand, TestClient, ClientToplevel) {
    let (mut f, client, _) = with_tablet();
    let first = window_ids(&f)[0];
    let config = parse("[input.tablet]\nbuttons = ['none', 'middle', 'back']\n").expect("valid");
    f.state_mut().use_config(config);
    let mut below = f.connect().expect("a client");
    let window = f.map_toplevel(&mut below).expect("a window");
    for id in window_ids(&f) {
        place_window(&mut f, id, 0.0, 0.0);
    }
    raise(&mut f, first);
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    pen.button(&mut f, BTN_STYLUS, true);
    if tip {
        pen.tip(&mut f, true);
    }
    told(&mut f, &mut below);
    f.disconnect(client).expect("gone");
    (f, pen, below, window)
}

fn raise(f: &mut Fixture, id: WindowId) {
    f.state_mut().apply_effect(Effect::Wm(WmOp::Raise(id)));
}

#[test]
fn a_stroke_whose_client_died_is_nobodys_until_all_is_up() {
    for tip in [false, true] {
        let (mut f, mut pen, mut below, _) = lost_stroke(tip);
        pen.moves(&mut f, 12.0, 10.0);
        pen.tip(&mut f, !tip);
        pen.moves(&mut f, 14.0, 10.0);
        pen.tip(&mut f, tip);
        pen.tip(&mut f, false);
        pen.moves(&mut f, 15.0, 10.0);
        assert_eq!(told(&mut f, &mut below).1, [], "{tip}");
        assert!(f.state().input.buttons().is_empty());
        pen.button(&mut f, BTN_STYLUS, false);
        assert_at_rest(&f);
        pen.moves(&mut f, 16.0, 10.0);
        pen.tip(&mut f, true);
        pen.tip(&mut f, false);
        let (_, pointer) = told(&mut f, &mut below);
        let button = BTN_LEFT;
        let pressed = SeatEvent::Button {
            button,
            pressed: true,
        };
        assert!(pointer.contains(&pressed), "the next is: {pointer:?}");
    }
}

/// A button that an agent's controls took during the stroke is up with it.
#[test]
fn a_client_that_dies_under_a_button_the_controls_took_leaves_nothing_held() {
    let (mut f, client, _) = with_tablet();
    let mut others = f.connect().expect("a client");
    f.map_toplevel(&mut others).expect("a window");
    let ids = window_ids(&f);
    place_window(&mut f, ids[0], 0.0, 0.0);
    place_window(&mut f, ids[1], 500.0, 400.0);
    delegate(&mut f, Scope::Window(ids[1]));
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 20.0);
    pen.tip(&mut f, true);
    pen.moves(&mut f, 520.0, 420.0);
    pen.button(&mut f, BTN_STYLUS, true);
    pen.tip(&mut f, false);
    f.disconnect(client).expect("gone");
    pen.moves(&mut f, 521.0, 420.0);
    pen.button(&mut f, BTN_STYLUS, false);
    assert_at_rest(&f);
    assert!(!f.state().agent_input_busy());
}

#[test]
fn a_mouse_works_on_beside_a_stroke_whose_client_died() {
    let (mut f, mut pen, mut below, window) = lost_stroke(false);
    let id = window_ids(&f)[0];
    let mut other = f.connect().expect("a client");
    let others = f.map_toplevel(&mut other).expect("a window");
    let mut ids = window_ids(&f);
    ids.retain(|&other| other != id);
    place_window(&mut f, ids[0], 0.0, 0.0);
    raise(&mut f, id);
    f.pointer_at(20.0, 20.0);
    f.roundtrip(&mut below).expect("a roundtrip");
    assert_eq!(below.pointer_focus(), Some(window.into()));
    raise(&mut f, ids[0]);
    pen.moves(&mut f, 12.0, 10.0);
    f.roundtrip(&mut other).expect("a roundtrip");
    assert_eq!(
        other.pointer_focus(),
        Some(others.into()),
        "what shows there"
    );
    assert_eq!(f.state().pointer_location(), Point::new(20.0, 20.0));
}

#[test]
fn a_surface_unmapped_under_the_tool_lets_it_go() {
    let (mut f, mut client, window) = with_tablet();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    told(&mut f, &mut client);
    client.unmap(window).expect("unmapped");
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::ProximityOut), "{said:?}");
    client.commit(window).expect("committed");
    f.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(window, ShmContents::Zero)
        .expect("mapped");
    let (said, _) = told(&mut f, &mut client);
    assert!(
        said.contains(&ToolSaid::ProximityIn(Some(window.into()), 0)),
        "without the tool moving: {said:?}"
    );
}

#[test]
fn a_client_that_lets_go_of_the_tablets_gets_a_mouse_from_the_next_stroke() {
    let (mut f, mut client, window) = with_tablet();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    pen.tip(&mut f, true);
    told(&mut f, &mut client);
    client.drop_tools();
    f.roundtrip(&mut client).expect("a roundtrip");
    pen.moves(&mut f, 12.0, 10.0);
    pen.tip(&mut f, false);
    pen.moves(&mut f, 13.0, 10.0);
    pen.tip(&mut f, true);
    let (_, pointer) = told(&mut f, &mut client);
    let down = SeatEvent::Button {
        button: BTN_LEFT,
        pressed: true,
    };
    assert!(pointer.contains(&down), "{pointer:?}");
    pen.tip(&mut f, false);
    assert_eq!(client.pointer_focus(), Some(window.into()));
    assert_at_rest(&f);
}

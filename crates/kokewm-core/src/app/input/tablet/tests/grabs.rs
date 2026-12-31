// SPDX-License-Identifier: GPL-3.0-or-later
//! What clients ask on a tool's press (moves, resizes, popups' grabs, drags), and the
//! constraints of the pointer.

use super::*;
use crate::config::parse;
use crate::testkit::client::{
    ClientPopup, ClientSurface, ConstraintEvent, ConstraintLifetime, DragEvent, PopupParent,
    PopupSpec, ResizeEdge, ShmContents, SourceEvent,
};
use crate::testkit::input_codes::{BTN_LEFT, BTN_STYLUS, BTN_STYLUS2};

const MIME: &str = "text/plain;charset=utf-8";

/// Opens a menu of `parent` at (10, 10) on it, 100x50, with a grab on the client's latest
/// press.
fn open_menu(f: &mut Fixture, client: &mut TestClient, parent: PopupParent) -> ClientPopup {
    let spec = PopupSpec::at((10, 10), (100, 50));
    let popup = client.create_popup(parent, spec).expect("a popup");
    client.grab_popup(popup).expect("a grab");
    client.commit_popup(popup).expect("committed");
    f.roundtrip(client).expect("a roundtrip");
    let contents = ShmContents::SizedPattern {
        width: 100,
        height: 50,
    };
    client.ack_popup_and_attach(popup, contents).expect("drawn");
    f.roundtrip(client).expect("a roundtrip");
    popup
}

fn entered(said: &[ToolSaid], surface: ClientSurface) -> bool {
    said.contains(&ToolSaid::ProximityIn(Some(surface), 0))
}

#[test]
fn a_client_moves_and_resizes_its_window_by_the_tools_press() {
    for resize in [false, true] {
        let (mut f, mut client, window) = with_tablet();
        let id = window_ids(&f)[0];
        let mut pen = Hand::pen();
        pen.comes(&mut f, 60.0, 40.0);
        pen.tip(&mut f, true);
        told(&mut f, &mut client);
        if resize {
            client
                .request_resize(window, ResizeEdge::BottomRight)
                .expect("a resize");
        } else {
            client.request_move(window).expect("a move");
        }
        f.roundtrip(&mut client).expect("a roundtrip");
        assert!(f.state().interactive.is_active());
        let before = f.state().windows.rect(id).expect("a window");
        pen.moves(&mut f, 160.0, 90.0);
        let (said, pointer) = told(&mut f, &mut client);
        assert!(
            said.contains(&ToolSaid::ProximityOut),
            "kokeWM's from there"
        );
        assert_eq!(pointer, []);
        pen.tip(&mut f, false);
        assert!(!f.state().interactive.is_active());
        let after = f.state().windows.rect(id).expect("a window");
        if !resize {
            assert_eq!(after.origin().x() - before.origin().x(), 100.0);
            assert_eq!(after.origin().y() - before.origin().y(), 50.0);
        }
        let (said, pointer) = told(&mut f, &mut client);
        if !resize {
            assert!(entered(&said, window.into()), "{said:?}");
        }
        assert_eq!(pointer, []);
        assert!(f.state().input.buttons().is_empty());
    }
}

#[test]
fn a_menu_opened_by_the_pen_keeps_it_and_a_touch_elsewhere_closes_it() {
    let (mut f, mut client, window) = with_tablet();
    let mut other = f.connect().expect("a client");
    f.map_toplevel(&mut other).expect("a window");
    let ids = window_ids(&f);
    place_window(&mut f, ids[1], 600.0, 400.0);
    let mut pen = Hand::pen();
    pen.comes(&mut f, 12.0, 12.0);
    pen.button(&mut f, BTN_STYLUS, true);
    pen.button(&mut f, BTN_STYLUS, false);
    told(&mut f, &mut client);
    let menu = open_menu(&mut f, &mut client, PopupParent::Toplevel(window));
    assert!(f.state().popup_grab_focus().is_some());
    let (said, pointer) = told(&mut f, &mut client);
    assert!(entered(&said, ClientSurface::Popup(menu)), "{said:?}");
    assert_eq!(pointer, []);

    // An item of the menu, then a menu of its own.
    pen.moves(&mut f, 50.0, 30.0);
    pen.tip(&mut f, true);
    let (said, pointer) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Down));
    assert_eq!(pointer, []);
    let nested = open_menu(&mut f, &mut client, PopupParent::Popup(menu));
    pen.tip(&mut f, false);
    assert!(f.state().popup_grab_focus().is_some());
    let (said, _) = told(&mut f, &mut client);
    assert!(entered(&said, ClientSurface::Popup(nested)), "{said:?}");
    pen.moves(&mut f, 100.0, 60.0);
    pen.tip(&mut f, true);
    pen.tip(&mut f, false);
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Up));
    assert_eq!(client.popups_done(), [], "a touch on the menus keeps them");

    // On its own window the client gets the touch, as it does a click.
    pen.moves(&mut f, 3.0, 40.0);
    pen.tip(&mut f, true);
    pen.tip(&mut f, false);
    let (said, _) = told(&mut f, &mut client);
    assert!(entered(&said, window.into()) && said.contains(&ToolSaid::Down));

    // Off it the menus go, and what is there gets the press, as a mouse's.
    told(&mut f, &mut other);
    pen.moves(&mut f, 610.0, 420.0);
    pen.tip(&mut f, true);
    pen.tip(&mut f, false);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.popups_done().len(), 2, "both");
    assert!(f.state().popup_grab_focus().is_none());
    let (_, pointer) = told(&mut f, &mut other);
    let button = |pressed| SeatEvent::Button {
        button: BTN_LEFT,
        pressed,
    };
    assert!(
        matches!(pointer[..], [SeatEvent::PointerEnter { .. }, ref press, ref release]
            if *press == button(true) && *release == button(false)),
        "{pointer:?}"
    );
}

#[test]
fn a_button_that_is_no_pointers_focuses_and_opens_a_menu_that_stays() {
    let (mut f, mut client, window) = with_tablet();
    let config = parse("[input.tablet]\nbuttons = ['none', 'middle', 'back']\n").expect("valid");
    f.use_config(config);
    let id = window_ids(&f)[0];
    let mut other = f.connect().expect("a client");
    f.map_toplevel(&mut other).expect("a window");
    assert_ne!(f.state().windows.focus(), Some(id));
    let mut pen = Hand::pen();
    pen.comes(&mut f, 12.0, 12.0);
    pen.button(&mut f, BTN_STYLUS, true);
    assert_eq!(f.state().windows.focus(), Some(id));
    pen.button(&mut f, BTN_STYLUS, false);
    told(&mut f, &mut client);
    open_menu(&mut f, &mut client, PopupParent::Toplevel(window));
    assert!(f.state().popup_grab_focus().is_some());
    assert_eq!(client.popups_done(), []);
}

/// The window a stroke began on keeps the focus, whatever the stroke is over when more of the
/// tool touches.
#[test]
fn what_touches_later_in_a_stroke_focuses_nothing_it_crosses() {
    let (mut f, mut client, _) = with_tablet();
    let config = parse("[input.tablet]\nbuttons = ['none', 'none', 'back']\n").expect("valid");
    f.use_config(config);
    let mut other = f.connect().expect("a client");
    f.map_toplevel(&mut other).expect("a window");
    let ids = window_ids(&f);
    place_window(&mut f, ids[0], 0.0, 0.0);
    place_window(&mut f, ids[1], 500.0, 400.0);
    let mut pen = Hand::pen();
    pen.comes(&mut f, 12.0, 12.0);
    pen.button(&mut f, BTN_STYLUS, true);
    pen.moves(&mut f, 520.0, 420.0);
    told(&mut f, &mut client);
    pen.button(&mut f, BTN_STYLUS2, true);
    pen.tip(&mut f, true);
    assert_eq!(f.state().windows.focus(), Some(ids[0]));
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Down), "{said:?}");
    assert_eq!(told(&mut f, &mut other), (vec![], vec![]));
    pen.tip(&mut f, false);
    // Back on its window the tip is the pointer's press again.
    pen.moves(&mut f, 12.0, 12.0);
    pen.tip(&mut f, true);
    assert_eq!(f.state().input.buttons(), [BTN_LEFT]);
    pen.tip(&mut f, false);
    pen.button(&mut f, BTN_STYLUS2, false);
    pen.button(&mut f, BTN_STYLUS, false);
    assert!(f.state().input.buttons().is_empty());
    assert!(!f.state().seat.pointer.is_grabbed());
}

#[test]
fn a_menu_opened_by_the_tip_held_down_lets_it_go_on() {
    let (mut f, mut client, window) = with_tablet();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 12.0, 12.0);
    pen.tip(&mut f, true);
    told(&mut f, &mut client);
    open_menu(&mut f, &mut client, PopupParent::Toplevel(window));
    pen.moves(&mut f, 50.0, 30.0);
    pen.tip(&mut f, false);
    let (said, pointer) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Motion(50.0, 30.0)), "{said:?}");
    assert!(said.contains(&ToolSaid::Up));
    assert_eq!(pointer, []);
    assert!(f.state().popup_grab_focus().is_some(), "the menu is open");
    assert!(f.state().input.buttons().is_empty());
}

#[test]
fn a_menu_of_a_client_without_tablets_works_as_by_a_mouse() {
    let (mut f, mut client, window) = without_support();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 12.0, 12.0);
    pen.button(&mut f, BTN_STYLUS, true);
    pen.button(&mut f, BTN_STYLUS, false);
    told(&mut f, &mut client);
    let menu = open_menu(&mut f, &mut client, PopupParent::Toplevel(window));
    assert!(f.state().popup_grab_focus().is_some());
    pen.moves(&mut f, 50.0, 30.0);
    pen.tip(&mut f, true);
    pen.tip(&mut f, false);
    let (_, pointer) = told(&mut f, &mut client);
    let press = SeatEvent::Button {
        button: BTN_LEFT,
        pressed: true,
    };
    assert!(pointer.contains(&press));
    assert_eq!(client.popups_done(), []);
    pen.moves(&mut f, 600.0, 400.0);
    pen.tip(&mut f, true);
    pen.tip(&mut f, false);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.popups_done(), [menu]);
}

#[test]
fn a_drag_goes_on_with_the_tool_and_drops_where_the_tip_goes_up() {
    for takes in [true, false] {
        let (mut f, mut source, window) = if takes {
            with_tablet()
        } else {
            without_support()
        };
        source.create_data_device().expect("a data device");
        let mut target = f.connect().expect("a client");
        target.create_data_device().expect("a data device");
        target.accept_drags(MIME);
        f.map_toplevel(&mut target).expect("a window");
        let ids = window_ids(&f);
        place_window(&mut f, ids[1], 200.0, 0.0);
        f.settle(&mut [&mut source, &mut target]).expect("settled");

        let mut pen = Hand::pen();
        pen.comes(&mut f, 10.0, 10.0);
        pen.tip(&mut f, true);
        told(&mut f, &mut source);
        source
            .start_drag(window, MIME, b"by pen", false)
            .expect("a drag");
        f.settle(&mut [&mut source, &mut target]).expect("settled");
        assert!(f.state().drag.is_some(), "takes tablets: {takes}");
        pen.moves(&mut f, 100.0, 10.0);
        pen.moves(&mut f, 210.0, 10.0);
        f.settle(&mut [&mut source, &mut target]).expect("settled");
        let events = target.drag_events().to_vec();
        assert!(
            (events.iter()).any(|e| matches!(e, DragEvent::Enter { .. })),
            "{events:?}"
        );
        pen.tip(&mut f, false);
        f.settle(&mut [&mut source, &mut target]).expect("settled");
        let events = target.drag_events().to_vec();
        assert!(events.contains(&DragEvent::Drop), "{events:?}");
        assert!(f.state().drag.is_none());
        assert!(!f.state().seat.pointer.is_grabbed());
        let (said, _) = told(&mut f, &mut source);
        assert_eq!(said.contains(&ToolSaid::ProximityOut), takes, "{said:?}");
        assert_eq!(said.contains(&ToolSaid::Up), takes);
    }
}

#[test]
fn a_drag_whose_tool_goes_away_is_cancelled() {
    let (mut f, mut source, window) = with_tablet();
    source.create_data_device().expect("a data device");
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    pen.tip(&mut f, true);
    told(&mut f, &mut source);
    source
        .start_drag(window, MIME, b"by pen", false)
        .expect("a drag");
    f.settle(&mut [&mut source]).expect("settled");
    unplug(&mut f, TABLET);
    f.settle(&mut [&mut source]).expect("settled");
    assert_eq!(source.source_events().last(), Some(&SourceEvent::Cancelled));
    assert!(f.state().drag.is_none());
    assert!(!f.state().seat.pointer.is_grabbed());
    assert!(f.state().input.buttons().is_empty());
}

#[test]
fn a_locked_pointer_hears_how_the_pen_moved_and_stays() {
    let (mut f, mut client, window) = without_support();
    client
        .create_relative_pointer()
        .expect("a relative pointer");
    let mut pen = Hand::pen();
    pen.comes(&mut f, 10.0, 10.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    let lock = client
        .lock_pointer(window, None, ConstraintLifetime::Persistent)
        .expect("a lock");
    f.roundtrip(&mut client).expect("a roundtrip");
    pen.moves(&mut f, 11.0, 10.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.constraint_events(lock), [ConstraintEvent::Locked]);
    pen.moves(&mut f, 20.0, 15.0);
    pen.moves(&mut f, 300.0, 200.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    let moved: Vec<_> = client
        .relative_motions()
        .iter()
        .map(|m| (m.dx, m.dy))
        .collect();
    assert_eq!(moved, [(9.0, 5.0), (280.0, 185.0)]);
    assert_eq!(f.state().pointer_location(), Point::new(10.0, 10.0));
    client.destroy_constraint(lock);
    f.roundtrip(&mut client).expect("a roundtrip");
    pen.moves(&mut f, 30.0, 30.0);
    assert_eq!(f.state().pointer_location(), Point::new(30.0, 30.0));
}

#[test]
fn a_pointer_a_client_locked_stays_while_its_window_has_the_pen() {
    let (mut f, mut client, window) = with_tablet();
    f.pointer_at(10.0, 10.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    let lock = client
        .lock_pointer(window, None, ConstraintLifetime::Persistent)
        .expect("a lock");
    f.roundtrip(&mut client).expect("a roundtrip");
    f.pointer_by(1.0, 1.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.constraint_events(lock), [ConstraintEvent::Locked]);
    told(&mut f, &mut client);

    let mut pen = Hand::pen();
    pen.comes(&mut f, 20.0, 20.0);
    pen.tip(&mut f, true);
    pen.moves(&mut f, 25.0, 20.0);
    pen.tip(&mut f, false);
    let (said, pointer) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Down) && said.contains(&ToolSaid::Motion(25.0, 20.0)));
    assert_eq!(pointer, [], "the pointer keeps still");
    assert_eq!(f.state().pointer_location(), Point::new(10.0, 10.0));
    assert_eq!(client.constraint_events(lock), [ConstraintEvent::Locked]);

    // Off the client's window the pen is the locked pointer.
    pen.moves(&mut f, 600.0, 400.0);
    assert_eq!(f.state().pointer_location(), Point::new(10.0, 10.0));
}

#[test]
fn a_tablets_mouse_moves_on_by_itself_while_its_client_locks_the_pointer() {
    let (mut f, mut client, window) = with_tablet();
    f.pointer_at(10.0, 10.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    let lock = client
        .lock_pointer(window, None, ConstraintLifetime::Persistent)
        .expect("a lock");
    f.roundtrip(&mut client).expect("a roundtrip");
    f.pointer_by(1.0, 1.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.constraint_events(lock), [ConstraintEvent::Locked]);
    let mut mouse = Hand::new(TABLET, tool(TabletToolType::Mouse, 9));
    for _ in 0..3 {
        mouse.delta = [5.0, 0.0];
        mouse.does(&mut f, ToolAction::Axis);
    }
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Motion(25.0, 10.0)), "{said:?}");
    assert_eq!(f.state().pointer_location(), Point::new(10.0, 10.0));

    // The lock goes during a stroke, which goes on from where it is.
    mouse.button(&mut f, BTN_LEFT, true);
    client.destroy_constraint(lock);
    told(&mut f, &mut client);
    mouse.delta = [5.0, 0.0];
    mouse.does(&mut f, ToolAction::Axis);
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Motion(30.0, 10.0)), "{said:?}");
}

#[test]
fn a_second_tool_draws_beside_the_first_without_the_pointer() {
    let (mut f, mut client, _) = with_tablet();
    let mut pen = Hand::pen();
    let mut other = Hand::new(TABLET, tool(TabletToolType::Brush, 55));
    pen.comes(&mut f, 10.0, 10.0);
    pen.tip(&mut f, true);
    other.comes(&mut f, 30.0, 30.0);
    other.tip(&mut f, true);
    other.moves(&mut f, 31.0, 30.0);
    pen.moves(&mut f, 11.0, 10.0);
    f.roundtrip(&mut client).expect("a roundtrip");
    let events = client.take_tool_events();
    let downs: Vec<_> = (events.iter())
        .filter(|(_, said)| *said == ToolSaid::Down)
        .map(|(tool, _)| tool.0)
        .collect();
    assert_eq!(downs, [0, 1]);
    assert!(events.contains(&(ClientTool(1), ToolSaid::Motion(31.0, 30.0))));
    assert_eq!(f.state().pointer_location(), Point::new(11.0, 10.0));
    assert_eq!(f.state().input.buttons(), [BTN_LEFT]);
    pen.tip(&mut f, false);
    assert!(f.state().input.buttons().is_empty());
    other.moves(&mut f, 32.0, 30.0);
    other.tip(&mut f, false);
    let (_, pointer) = told(&mut f, &mut client);
    assert_eq!(pointer, []);
    assert_eq!(f.state().pointer_location(), Point::new(32.0, 30.0));

    // Where no client takes it, a second tool does nothing meanwhile.
    pen.tip(&mut f, true);
    other.moves(&mut f, 600.0, 400.0);
    other.tip(&mut f, true);
    other.tip(&mut f, false);
    assert_eq!(f.state().input.buttons(), [BTN_LEFT]);
    pen.tip(&mut f, false);
}

#[test]
fn a_menu_opened_by_a_button_held_takes_the_tip_and_the_stroke_goes_on() {
    let (mut f, mut client, window) = with_tablet();
    let mut pen = Hand::pen();
    pen.comes(&mut f, 12.0, 12.0);
    pen.button(&mut f, BTN_STYLUS, true);
    told(&mut f, &mut client);
    let menu = open_menu(&mut f, &mut client, PopupParent::Toplevel(window));
    pen.moves(&mut f, 50.0, 30.0);
    pen.tip(&mut f, true);
    pen.tip(&mut f, false);
    f.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(client.popups_done(), [], "the tip chose in it");
    client.destroy_popup(menu).expect("destroyed");
    f.roundtrip(&mut client).expect("a roundtrip");
    told(&mut f, &mut client);

    // The menu is gone with the button still down: another touch is the client's as well.
    pen.tip(&mut f, true);
    pen.moves(&mut f, 20.0, 20.0);
    let (said, pointer) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Down), "{said:?}");
    assert!(!said.contains(&ToolSaid::ProximityOut), "{said:?}");
    assert_eq!(pointer, []);
    pen.tip(&mut f, false);
    pen.button(&mut f, BTN_STYLUS, false);
    told(&mut f, &mut client);
    assert!(f.state().input.buttons().is_empty());
    assert!(!f.state().seat.pointer.is_grabbed());
}

#[test]
fn a_touch_of_the_clients_other_window_focuses_it_beside_an_open_menu() {
    let (mut f, mut client, window) = with_tablet();
    f.map_toplevel(&mut client).expect("another window");
    let ids = window_ids(&f);
    place_window(&mut f, ids[0], 0.0, 0.0);
    place_window(&mut f, ids[1], 600.0, 400.0);
    focus(&mut f, ids[0]);
    let mut pen = Hand::pen();
    pen.comes(&mut f, 12.0, 12.0);
    pen.button(&mut f, BTN_STYLUS, true);
    pen.button(&mut f, BTN_STYLUS, false);
    told(&mut f, &mut client);
    open_menu(&mut f, &mut client, PopupParent::Toplevel(window));
    pen.moves(&mut f, 610.0, 410.0);
    pen.tip(&mut f, true);
    pen.tip(&mut f, false);
    let (said, _) = told(&mut f, &mut client);
    assert!(said.contains(&ToolSaid::Down));
    assert_eq!(f.state().windows().focus(), Some(ids[1]));
}

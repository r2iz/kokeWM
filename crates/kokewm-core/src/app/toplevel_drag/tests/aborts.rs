// SPDX-License-Identifier: GPL-3.0-or-later
//! Every way a drag that carries a window, or may, ends without the user's drop: whatever is
//! attached then, nothing is left of the drag, no snap zone takes the window, and it stays
//! where it went for its client to close.

use super::*;
use crate::app::overview::{End, Mode};
use crate::input::InputEvent;
use crate::testkit::input_codes::{BTN_RIGHT, KEY_A, KEY_ESC};

/// Where the pointer is as each drag ends: in the zone that maximizes a window dropped there.
const AT_THE_TOP: (f64, f64) = (300.0, 0.0);

/// What is attached to the drag that ends.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Attached {
    /// A mapped window, which the drag carries.
    Carried,
    /// A window that has its configure, and did not map.
    Configured,
    /// A window whose client did not commit it.
    New,
    /// None: the one that was unmapped.
    Unmapped,
    /// None ever.
    Nothing,
}

const ATTACHED: [Attached; 5] = [
    Attached::Carried,
    Attached::Configured,
    Attached::New,
    Attached::Unmapped,
    Attached::Nothing,
];

/// A drag at [`AT_THE_TOP`] with `attached`: its toplevel drag, and the window.
fn dragging(attached: Attached) -> (Tabs, ClientToplevelDrag, Option<(ClientToplevel, WindowId)>) {
    let mut tabs = Tabs::new();
    let drag = tabs.drag();
    let tab = (attached != Attached::Nothing).then(|| {
        let (tab, id) = tabs.new_tab();
        tabs.attach(&drag, tab);
        (tab, id)
    });
    if let Some((tab, _)) = tab {
        match attached {
            Attached::Carried => tabs.map(tab),
            Attached::Configured => {
                tabs.browser.commit(tab).expect("the initial commit");
                tabs.both();
            }
            Attached::Unmapped => {
                tabs.map(tab);
                tabs.browser.unmap(tab).expect("unmapped");
                tabs.both();
            }
            Attached::New | Attached::Nothing => {}
        }
    }
    tabs.move_to(AT_THE_TOP);
    (tabs, drag, tab)
}

/// Ends a drag with `abort` for each of what may be attached. The client is told of the
/// cancel (not of a drop) if `told`; `after` puts back what the abort changed besides.
fn aborts(told: bool, abort: impl Fn(&mut Tabs, &ClientToplevelDrag), after: impl Fn(&mut Tabs)) {
    for attached in ATTACHED {
        let (mut tabs, drag, tab) = dragging(attached);
        let carried = attached == Attached::Carried;
        assert_eq!(tabs.fixture.state().interactive.is_active(), carried);
        abort(&mut tabs, &drag);
        tabs.both();

        tabs.assert_nothing_dragged();
        let expected: &[SourceEvent] = if told { &[SourceEvent::Cancelled] } else { &[] };
        assert_eq!(tabs.browser.source_events(), expected, "{attached:?}");
        let output = tabs.fixture.output_id();
        assert!(tabs.fixture.state().scene_snap_preview(output).is_none());
        after(&mut tabs);
        tabs.both();
        tabs.assert_nothing_dragged();
        if tabs.fixture.state().input.buttons().contains(&BTN_LEFT) {
            tabs.release();
        }

        // The client may still show a window it had not mapped.
        if let Some((tab, id)) = tab {
            match attached {
                Attached::Carried => {}
                Attached::New => tabs.map(tab),
                _ => {
                    tabs.browser
                        .ack_configure_and_attach(tab)
                        .expect("configured");
                    tabs.both();
                }
            }
            assert!(tabs.fixture.state().windows().is_mapped(id));
            assert_eq!(tabs.mode(id), WindowMode::Normal);
            let there = tabs.rect(id) == Tabs::held_at(AT_THE_TOP);
            assert_eq!(there, attached != Attached::Unmapped, "{attached:?}");
        }
        assert!(tabs.fixture.state().toplevel_drag.landing.is_none());
        assert_eq!(tabs.fixture.state().toplevel_drag.placed, None);
        tabs.assert_nothing_dragged();
        drag.destroy();
        tabs.both();
        assert!(tabs.browser.protocol_error().is_none(), "{attached:?}");
        tabs.assert_over();
    }
}

#[test]
fn escape_cancels_the_drag() {
    aborts(
        true,
        |tabs, _| {
            tabs.browser.take_seat_events();
            tabs.fixture.key(KEY_ESC, true);
        },
        |tabs| {
            tabs.fixture.key(KEY_ESC, false);
            tabs.fixture.key(KEY_A, true);
            tabs.fixture.key(KEY_A, false);
            tabs.both();
            let keys = [tabs.browser.keys(), tabs.other.keys()].concat();
            assert_eq!(keys, [(KEY_A, true), (KEY_A, false)], "no Escape");
        },
    );
}

/// The rest of the click belongs to the drag that Escape or its client ended: the client under
/// the pointer, which never saw the press, sees no release, and has the pointer after it.
#[test]
fn the_click_of_a_drag_given_up_reaches_no_client() {
    the_rest_of_the_click_after(|tabs, _| {
        tabs.fixture.key(KEY_ESC, true);
        tabs.fixture.key(KEY_ESC, false);
    });
    the_rest_of_the_click_after(|tabs, drag| {
        drag.destroy();
        tabs.both();
    });
}

fn the_rest_of_the_click_after(give_up: impl FnOnce(&mut Tabs, &ClientToplevelDrag)) {
    let (mut tabs, drag, _, _) = Tabs::carrying();
    tabs.move_to(TARGET);
    tabs.other.take_seat_events();
    give_up(&mut tabs, &drag);
    tabs.assert_nothing_dragged();
    tabs.place(tabs.target_id, (300.0, 200.0));
    tabs.move_to((310.0, 210.0));
    assert_eq!(tabs.other.seat_events(), [], "no pointer yet");
    tabs.release();

    let seen = tabs.other.take_seat_events();
    assert!(
        matches!(seen[..], [SeatEvent::PointerEnter { .. }]),
        "{seen:?}"
    );
    tabs.fixture.button(BTN_LEFT, true);
    tabs.both();
    assert!(tabs.other.press_serial().is_some(), "the next click");
    tabs.release();
    tabs.assert_nothing_dragged();
}

/// With the drag's button down still after Escape, another button moves a window as ever.
#[test]
fn a_window_moves_while_the_click_that_escape_ended_goes_on() {
    let mut tabs = Tabs::new();
    let (tab, id) = tabs.new_tab();
    tabs.browser
        .decorate(tab, Some(DecorationMode::Server))
        .expect("a decoration");
    tabs.map(tab);
    tabs.place(id, (300.0, 200.0));
    let _drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    tabs.fixture.pointer_at(PRESS.0, PRESS.1);
    tabs.fixture.button(BTN_RIGHT, true);
    tabs.both();
    tabs.start();
    assert_eq!(tabs.fixture.census().count(DRAGS), 1);
    tabs.fixture.key(KEY_ESC, true);
    tabs.fixture.key(KEY_ESC, false);
    tabs.both();
    tabs.assert_nothing_dragged();

    let title = (320.0, 204.0);
    tabs.fixture.pointer_at(title.0, title.1);
    tabs.fixture.button(BTN_LEFT, true);
    tabs.move_to((title.0 + 40.0, title.1 + 30.0));
    assert_eq!(tabs.rect(id).origin(), Point::new(340.0, 230.0));
    tabs.fixture.button(BTN_LEFT, false);
    tabs.fixture.button(BTN_RIGHT, false);
    // Off the title bar, whose cursor is kokeWM's.
    tabs.move_to(NOWHERE);
    tabs.assert_nothing_dragged();
}

/// The surface the drag was pressed on goes: Smithay cancels the drag with the next motion,
/// which takes the window nowhere, nor to the zone it reaches.
#[test]
fn the_pressed_surface_going_cancels_the_drag() {
    let (mut tabs, _, _, id) = Tabs::carrying();
    let strip = tabs.strip;
    tabs.browser.destroy_toplevel(strip).expect("destroyed");
    tabs.both();
    tabs.move_to(AT_THE_TOP);

    assert_eq!(tabs.browser.source_events(), [SourceEvent::Cancelled]);
    assert_eq!(tabs.mode(id), WindowMode::Normal);
    assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE));
    tabs.assert_nothing_dragged();
    tabs.assert_over();
}

/// A plain drag's Escape is its client's, as before.
#[test]
fn escape_reaches_the_client_of_a_plain_drag() {
    let mut tabs = Tabs::new();
    tabs.press();
    tabs.start();
    tabs.browser.take_seat_events();
    tabs.fixture.key(KEY_ESC, true);
    tabs.fixture.key(KEY_ESC, false);
    tabs.both();
    assert_eq!(tabs.fixture.census().count(DRAGS), 1);
    assert_eq!(tabs.browser.keys(), [(KEY_ESC, true), (KEY_ESC, false)]);
}

/// Without an input event after it.
#[test]
fn the_source_going_ends_the_drag() {
    aborts(
        false,
        |tabs, _| tabs.browser.destroy_drag_source().expect("destroyed"),
        |_| {},
    );
}

#[test]
fn the_lock_ends_the_drag() {
    aborts(
        true,
        |tabs, _| tabs.other.lock_session().expect("a lock"),
        |tabs| {
            let output = tabs.fixture.output_id();
            assert!(tabs.fixture.state_mut().scene_lock(output).is_some());
            tabs.fixture.state_mut().lock_frame_shown(output);
            tabs.both();
            tabs.release();
            tabs.other.unlock_session().expect("an unlock");
        },
    );
}

/// The session paused (a VT switch): the buttons go up, which is no drop.
#[test]
fn the_sessions_pause_ends_the_drag() {
    aborts(
        true,
        |tabs, _| tabs.fixture.inject(InputEvent::PointerReset),
        |_| {},
    );
}

/// The nested window lost the pointer.
#[test]
fn the_pointer_leaving_ends_the_drag() {
    aborts(
        true,
        |tabs, _| tabs.fixture.inject(InputEvent::PointerLeft),
        |tabs| tabs.fixture.pointer_at(AT_THE_TOP.0, AT_THE_TOP.1),
    );
}

#[test]
fn an_overview_mode_ends_the_drag() {
    aborts(
        true,
        |tabs, _| {
            let output = tabs.fixture.output_id();
            tabs.fixture
                .state_mut()
                .open_overview(Mode::Expo, output, None);
        },
        |tabs| {
            tabs.release();
            tabs.fixture.state_mut().end_overview(End::VtLeft);
        },
    );
}

/// XML's `ongoing_drag`, which kokeWM lets pass: the client is done with the drag.
#[test]
fn the_toplevel_drag_going_ends_the_drag() {
    aborts(true, |_, drag| drag.destroy(), |_| {});
}

/// As Chromium does when its carried window, or the one the drag is over, closes: the toplevel
/// drag goes just before its source.
#[test]
fn a_client_that_tears_its_drag_down_lives_on() {
    for (over, carried_goes) in [(NOWHERE, true), (NOWHERE, false), (TARGET, false)] {
        let (mut tabs, drag, tab, _) = Tabs::carrying();
        tabs.move_to(over);
        if carried_goes {
            tabs.browser.destroy_toplevel(tab).expect("closed");
        } else if over == TARGET {
            let target = tabs.target;
            tabs.other.destroy_toplevel(target).expect("closed");
            tabs.both();
        }
        drag.destroy();
        tabs.browser.destroy_drag_source().expect("destroyed");
        tabs.both();

        tabs.assert_nothing_dragged();
        assert!(tabs.browser.protocol_error().is_none());
        tabs.assert_over();
    }
}

/// The client goes with everything it had: its windows, its source, its toplevel drag.
#[test]
fn the_client_going_ends_the_drag() {
    for attached in ATTACHED {
        let (tabs, _, _) = dragging(attached);
        the_browser_goes(tabs);
    }
}

fn the_browser_goes(tabs: Tabs) {
    let Tabs {
        mut fixture,
        browser,
        mut other,
        target_id,
        ..
    } = tabs;
    fixture.disconnect(browser).expect("disconnected");
    fixture.settle(&mut [&mut other]).expect("settled");

    let state = fixture.state();
    assert!(state.drag.is_none(), "a drag goes on");
    assert!(!state.interactive.is_active());
    assert_eq!(state.cursor.overridden(), None);
    assert!(state.toplevel_drag.landing.is_none());
    assert_eq!(fixture.census().count(DRAGS), 0);
    fixture.button(BTN_LEFT, false);
    fixture.click(TARGET.0, TARGET.1);
    fixture.settle(&mut [&mut other]).expect("settled");
    assert_eq!(fixture.state().windows().focus(), Some(target_id));
    assert!(other.press_serial().is_some(), "the click arrives");
}

/// What may end a drag, or come after it with the button down still.
#[derive(Copy, Clone, Debug)]
enum WayOut {
    Release,
    Escape,
    Lock,
    SourceGoes,
    ClientGoes,
}

const WAYS_OUT: [WayOut; 5] = [
    WayOut::Release,
    WayOut::Escape,
    WayOut::Lock,
    WayOut::SourceGoes,
    WayOut::ClientGoes,
];

/// Goes `way` out of the browser's `drag`: nothing is left of it, and its client may let the
/// toplevel drag go.
fn leaves_by(mut tabs: Tabs, drag: &ClientToplevelDrag, way: WayOut) {
    match way {
        WayOut::Release => tabs.release(),
        WayOut::Escape => {
            tabs.fixture.key(KEY_ESC, true);
            tabs.fixture.key(KEY_ESC, false);
        }
        WayOut::Lock => {
            tabs.other.lock_session().expect("a lock");
            tabs.both();
            tabs.assert_nothing_dragged();
            let output = tabs.fixture.output_id();
            assert!(tabs.fixture.state_mut().scene_lock(output).is_some());
            tabs.fixture.state_mut().lock_frame_shown(output);
            tabs.both();
            tabs.release();
            tabs.other.unlock_session().expect("an unlock");
        }
        // The client of a drag that was cancelled has none any more.
        WayOut::SourceGoes if tabs.browser.drag_source().is_none() => tabs.release(),
        WayOut::SourceGoes => tabs.browser.destroy_drag_source().expect("destroyed"),
        WayOut::ClientGoes => return the_browser_goes(tabs),
    }
    tabs.both();
    tabs.assert_nothing_dragged();
    drag.destroy();
    tabs.both();
    assert!(tabs.browser.protocol_error().is_none(), "{way:?}");
    tabs.assert_over();
}

/// The pressed surface goes, and a window is attached before the pointer moves: kokeWM giving
/// that window the focus is what has Smithay end the drag, and nothing carries it then.
#[test]
fn a_window_attached_after_the_pressed_surface_went_is_not_carried() {
    for way in WAYS_OUT {
        for of_a_subsurface in [true, false] {
            let mut tabs = Tabs::new();
            let strip = tabs.strip;
            let (tab, id) = tabs.new_tab();
            tabs.map(tab);
            tabs.place(id, (300.0, 200.0));
            let part = of_a_subsurface.then(|| {
                let part = tabs.browser.create_subsurface(strip, (0, 0));
                let part = part.expect("a subsurface");
                tabs.browser
                    .attach_subsurface_shm(part, ShmContents::Zero)
                    .expect("attached");
                tabs.browser.commit(strip).expect("its place");
                tabs.both();
                part
            });
            let drag = tabs.drag();
            if part.is_none() {
                // Behind the browser's window, which the pointer is on.
                tabs.place(id, (0.0, 0.0));
            }
            let there = tabs.rect(id);
            match part {
                Some(part) => {
                    let gone = tabs.browser.destroy_subsurface_role(part);
                    gone.expect("destroyed");
                    let gone = tabs.browser.destroy_subsurface_surface(part);
                    gone.expect("destroyed");
                }
                None => tabs.browser.destroy_toplevel(strip).expect("destroyed"),
            }
            tabs.attach(&drag, tab);

            tabs.assert_nothing_dragged();
            let told = tabs.browser.source_events();
            assert_eq!(told.last(), Some(&SourceEvent::Cancelled));
            assert!(!told.contains(&SourceEvent::DropPerformed), "{told:?}");
            tabs.move_to(TARGET);
            assert_eq!(tabs.rect(id), there, "{way:?}, {of_a_subsurface}");
            leaves_by(tabs, &drag, way);
        }
    }
}

/// A drag on the press that opened its client's menu, whose grab has the pointer: it carries
/// its window and ends as any other.
#[test]
fn a_drag_on_an_open_menus_press_carries_its_window() {
    for way in WAYS_OUT {
        let mut tabs = Tabs::new();
        let strip = tabs.strip;
        let (tab, id) = tabs.new_tab();
        tabs.map(tab);
        let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
        tabs.attach(&drag, tab);
        tabs.press();
        let menu = tabs
            .browser
            .create_popup(
                PopupParent::Toplevel(strip),
                PopupSpec::at((20, 20), (30, 20)),
            )
            .expect("a popup");
        tabs.browser.grab_popup(menu).expect("a grab request");
        tabs.browser.commit_popup(menu).expect("the initial commit");
        tabs.both();
        assert!(tabs.fixture.state().seat.pointer.is_grabbed());
        tabs.start();
        assert_eq!(tabs.browser.popups_done(), [menu]);
        assert!(tabs.is_carried(id));
        tabs.move_to(NOWHERE);
        assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE));
        leaves_by(tabs, &drag, way);
    }
}

/// The output the pointer and the window are on goes: the drag goes on on the one left, and
/// the window comes back to the pointer.
#[test]
fn an_output_going_leaves_the_drag_whole() {
    let mut tabs = Tabs::on(Fixture::two_outputs().expect("a fixture"));
    let drag = tabs.drag();
    let (tab, id) = tabs.new_tab();
    tabs.attach(&drag, tab);
    tabs.map(tab);
    tabs.move_to((1500.0, 200.0));
    let outputs = tabs.fixture.output_ids();
    tabs.fixture.remove_output(outputs[1]);
    tabs.both();

    assert!(tabs.is_carried(id));
    tabs.move_to(NOWHERE);
    assert_eq!(tabs.rect(id), Tabs::held_at(NOWHERE));
    assert_eq!(tabs.browser.entered_output_names(tab), ["fixture-1"]);
    tabs.release();
    tabs.assert_over();
}

/// A drag of a virtual pointer: its device going lets its button go, as the user would.
#[test]
fn a_virtual_pointer_going_ends_the_drag() {
    use wayland_client::protocol::wl_pointer::ButtonState::Pressed;
    for with_its_client in [false, true] {
        let mut tabs = Tabs::new();
        let mut remote = tabs.fixture.connect().expect("a client");
        let pointer = remote.virtual_pointer(None).expect("a virtual pointer");
        let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
        tabs.fixture.pointer_at(PRESS.0, PRESS.1);
        pointer.button(0, BTN_LEFT, Pressed);
        pointer.frame();
        tabs.fixture.roundtrip(&mut remote).expect("a roundtrip");
        tabs.both();
        tabs.start();
        let (tab, id) = tabs.new_tab();
        tabs.attach(&drag, tab);
        tabs.map(tab);
        pointer.motion(0, 290.0, 190.0);
        pointer.frame();
        tabs.fixture.roundtrip(&mut remote).expect("a roundtrip");
        tabs.both();
        assert_eq!(tabs.rect(id), Tabs::held_at((300.0, 200.0)));

        if with_its_client {
            tabs.fixture.disconnect(remote).expect("disconnected");
        } else {
            pointer.destroy();
            tabs.fixture.roundtrip(&mut remote).expect("a roundtrip");
        }
        tabs.both();
        assert_eq!(tabs.rect(id), Tabs::held_at((300.0, 200.0)));
        tabs.assert_over();
    }
}

/// The client starts another drag from the same press: the first one is cancelled, its window
/// let go, and the new one carries its own.
#[test]
fn another_drag_of_the_press_takes_over() {
    let (mut tabs, _, _, first) = Tabs::carrying();
    let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    let (second, second_id) = tabs.new_tab();
    tabs.map(second);
    tabs.attach(&drag, second);
    tabs.start();
    assert!(tabs.is_carried(second_id));
    tabs.move_to((300.0, 200.0));

    assert_eq!(tabs.rect(first), Tabs::held_at(NOWHERE));
    assert_eq!(tabs.rect(second_id), Tabs::held_at((300.0, 200.0)));
    tabs.release();
    tabs.assert_over();
}

fn show_agent_controls(fixture: &mut Fixture) {
    let output = fixture.output_id();
    let state = fixture.state_mut();
    assert!(!state.agent_panels(output).is_empty());
    let frame = crate::output::FrameId(state.agent_revision());
    state.agent_submitted(output, frame);
    state.agent_shown(output, frame);
}

/// A window an agent controls is not taken from it.
#[test]
fn an_agents_window_is_not_carried() {
    use crate::app::agent::{Decision, Scope};
    let mut tabs = Tabs::new();
    let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    let (tab, tab_id) = tabs.new_tab();
    tabs.map(tab);
    let state = tabs.fixture.state_mut();
    let peer = state.agent_connect(200).expect("an agent");
    state
        .agent_propose(peer, Scope::Window(tab_id))
        .expect("a request");
    show_agent_controls(&mut tabs.fixture);
    let revision = tabs.fixture.state().agent_revision();
    tabs.fixture
        .state_mut()
        .agent_decide(revision, Decision::Allow);
    show_agent_controls(&mut tabs.fixture);
    assert!(tabs.fixture.state().agent_blocked(tab_id));
    tabs.press();
    tabs.start();
    let before = tabs.rect(tab_id);
    let front = tabs.front();
    tabs.attach(&drag, tab);
    tabs.move_to(NOWHERE);
    tabs.browser
        .ack_configure_and_attach(tab)
        .expect("a commit");
    tabs.both();

    assert_eq!(tabs.fixture.census().count(DRAGS), 1);
    assert_eq!(tabs.rect(tab_id), before);
    assert_eq!(tabs.front(), front, "nor does it come to the front");
    tabs.release();
    tabs.assert_nothing_dragged();
}

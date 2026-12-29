// SPDX-License-Identifier: GPL-3.0-or-later
//! A client's drag beside virtual outputs (ADR-051): what it carries goes to the one the user
//! took it to, to no later one in its place, and no other window of the client's to any.

use super::*;
use crate::app::agent::Scope;
use crate::app::virtual_outputs::{VirtualId, mode};
use crate::input::OutputId;
use crate::output::configure::HeadId;
use crate::testkit::client::ClientError;

impl Tabs {
    fn come(&mut self) -> (VirtualId, OutputId) {
        let mode = mode(1280, 720, 60).expect("a mode");
        let of = (self.fixture.state_mut().want_virtual_output(mode)).expect("room");
        let made = self.fixture.follow_virtual_outputs();
        self.both();
        (of, *made.last().expect("an output"))
    }

    fn go(&mut self, of: VirtualId) {
        self.fixture.state_mut().drop_virtual_output(of);
        self.fixture.follow_virtual_outputs();
        self.both();
    }

    /// The user takes the pointer to `at` of `output`.
    fn move_onto(&mut self, output: OutputId, at: (f64, f64)) {
        self.fixture.inject(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(at.0, at.1),
            time_us: 1,
        });
        self.both();
    }

    /// The browser's window takes the size it was asked for last, if it was asked for one since.
    fn answer(&mut self) {
        self.both();
        let taken = self.browser.ack_configure_and_attach(self.strip);
        assert!(matches!(taken, Ok(()) | Err(ClientError::NotConfigured)));
        self.both();
    }

    fn output_of(&self, id: WindowId) -> Option<OutputId> {
        self.fixture.state().windows().output_of(id)
    }

    /// The browser's window is on the virtual output `made`, and the user presses on it there.
    fn press_shared(&mut self, made: OutputId) {
        let state = self.fixture.state_mut();
        let name = state.outputs.get(made).expect("there").output.name();
        let sent = state.send_window(self.strip_id, None, Some(&name));
        sent.expect("sent");
        self.answer();
        assert_eq!(self.output_of(self.strip_id), Some(made));
        let frame = self.fixture.state().output_frame(made).expect("there");
        let there = self.rect(self.strip_id).origin();
        let at = (
            there.x() - f64::from(frame.origin().x()) + PRESS.0,
            there.y() - f64::from(frame.origin().y()) + PRESS.1,
        );
        self.move_onto(made, at);
        self.fixture.button(BTN_LEFT, true);
        self.both();
    }
}

/// The virtual output goes while the pointer holds the new tab over it, and another comes in its
/// place before the pointer moves again: neither the tab, whenever it maps, nor the pointer is
/// on that one.
#[test]
fn a_tab_held_over_a_virtual_output_that_went_goes_to_no_later_one() {
    for monitor in [true, false] {
        for maps_first in [true, false] {
            let case = format!("monitor: {monitor}, maps first: {maps_first}");
            let mut tabs = Tabs::new();
            let own = tabs.fixture.output_id();
            let own_frame = tabs.fixture.state().output_frame(own).expect("a frame");
            let (of, made) = tabs.come();
            let there = tabs.fixture.state().output_frame(made);
            let drag = tabs.drag();
            let (tab, id) = tabs.new_tab();
            tabs.attach(&drag, tab);
            tabs.move_onto(made, (300.0, 200.0));
            assert!(tabs.fixture.state().shows_pointer(made));
            if !monitor {
                assert!(tabs.fixture.state_mut().remove_output(own));
                tabs.fixture.follow_virtual_outputs();
            }
            tabs.go(of);
            let (_, next) = tabs.come();
            let again = tabs.fixture.state().output_frame(next);
            assert_eq!(again, there, "{case}: it lies where the first did");
            assert!(!tabs.fixture.state().shows_pointer(next), "{case}");

            if maps_first {
                tabs.map(tab);
                assert_ne!(tabs.output_of(id), Some(next), "{case}: held");
                tabs.release();
            } else {
                tabs.release();
                tabs.map(tab);
            }

            assert!(tabs.fixture.state().windows().is_mapped(id));
            assert_ne!(tabs.output_of(id), Some(next), "{case}");
            let mut on = own;
            if !monitor {
                on = tabs.fixture.plug_output("fixture-2", own_frame, HeadId(7));
                tabs.both();
            }
            assert_eq!(tabs.output_of(id), Some(on), "{case}");
            let entered = tabs.browser.entered_output_names(tab);
            assert!(!entered.iter().any(|n| n.starts_with("VIRTUAL")), "{case}");
        }
    }
}

/// The user presses on a shared window, and its client names another one, on a monitor, for the
/// drag or a move: that stays there.
#[test]
fn a_press_on_a_shared_window_takes_no_other_along() {
    #[derive(Copy, Clone, Debug)]
    enum Asks {
        Attached,
        AttachedUnmapped,
        Moved,
    }
    for asks in [Asks::Attached, Asks::AttachedUnmapped, Asks::Moved] {
        let mut tabs = Tabs::new();
        let monitor = tabs.fixture.output_id();
        let (other, other_id) = tabs.new_tab();
        tabs.map(other);
        tabs.place(other_id, (100.0, 100.0));
        let (_, made) = tabs.come();
        let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
        tabs.press_shared(made);
        match asks {
            Asks::Attached => {
                tabs.start();
                tabs.attach(&drag, other);
            }
            Asks::AttachedUnmapped => {
                tabs.start();
                tabs.browser.unmap(other).expect("unmapped");
                tabs.both();
                tabs.attach(&drag, other);
                let configured = tabs.browser.ack_configure_and_attach(other);
                configured.expect("configured");
                tabs.both();
            }
            Asks::Moved => {
                tabs.browser.request_move(other).expect("a request");
                tabs.both();
            }
        }
        let on = |tabs: &Tabs| (tabs.output_of(other_id), tabs.output_of(tabs.strip_id));
        assert_eq!(on(&tabs), (Some(monitor), Some(made)), "{asks:?}");
        tabs.fixture.pointer_by(40.0, 30.0);
        tabs.both();
        assert_eq!(on(&tabs), (Some(monitor), Some(made)), "{asks:?}, moved");
        tabs.release();
        assert_eq!(on(&tabs), (Some(monitor), Some(made)), "{asks:?}, let go");
        assert_eq!(tabs.browser.entered_output_names(other), ["fixture-1"]);
    }
}

/// What the user does take along from a shared window: that window, and a tab taken out of it,
/// whether it maps before it is attached or after.
#[test]
fn a_press_on_a_shared_window_takes_it_and_its_new_tabs_along() {
    for (new, maps_first) in [(true, true), (true, false), (false, false)] {
        let mut tabs = Tabs::new();
        let monitor = tabs.fixture.output_id();
        let (_, made) = tabs.come();
        let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
        tabs.press_shared(made);
        tabs.start();
        let (window, id) = if new {
            tabs.new_tab()
        } else {
            (tabs.strip, tabs.strip_id)
        };
        if maps_first {
            tabs.map(window);
        }
        tabs.attach(&drag, window);
        if new && !maps_first {
            tabs.map(window);
        }
        assert_eq!(tabs.output_of(id), Some(made), "{new}, {maps_first}");
        assert!(tabs.is_carried(id));
        tabs.move_onto(monitor, (300.0, 200.0));
        assert_eq!(tabs.output_of(id), Some(monitor), "{new}, {maps_first}");
        tabs.release();
        assert_eq!(tabs.output_of(id), Some(monitor), "{new}, {maps_first}");
    }
}

/// The user, or the policy, sends the window back after the press, and its client has it go with
/// the pointer then, which is on the shared output still: it stays on the monitor, also while it
/// has yet to take a size it waits for there.
#[test]
fn a_shared_window_sent_back_after_the_press_stays_there() {
    #[derive(Copy, Clone, Debug, PartialEq)]
    enum Waits {
        No,
        Resized,
        Maximized,
    }
    let ways = [
        (Waits::No, false),
        (Waits::No, true),
        (Waits::Resized, false),
        (Waits::Resized, true),
        (Waits::Maximized, false),
    ];
    let cases = ways.into_iter().flat_map(|way| {
        let asked = [(true, true), (true, false), (false, true), (false, false)];
        asked.map(|(drags, answers_first)| (way, drags, answers_first))
    });
    for ((waits, policy), drags, answers_first) in cases {
        let case = format!("{waits:?}, policy: {policy}, {drags}, {answers_first}");
        let mut tabs = Tabs::new();
        let monitor = tabs.fixture.output_id();
        let (_, made) = tabs.come();
        let id = tabs.strip_id;
        if waits == Waits::Maximized {
            let mode = Effect::Wm(WmOp::SetMode(id, WindowMode::Maximized));
            tabs.fixture.state_mut().apply_effect(mode);
            tabs.answer();
        }
        let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
        tabs.press_shared(made);
        if drags {
            tabs.start();
        }
        let state = tabs.fixture.state_mut();
        if waits == Waits::Resized {
            state.resize_window(id, (200.0, 150.0)).expect("asked");
        }
        if policy {
            let to = rect(100.0, 100.0, 64.0, 48.0);
            state.apply_batch(vec![Effect::Wm(WmOp::Place(id, to))]);
        } else {
            let sent = state.send_window(id, None, Some("fixture-1"));
            sent.expect("sent");
        }
        if answers_first {
            tabs.answer();
        }

        if drags {
            tabs.attach(&drag, tabs.strip);
        } else {
            tabs.browser.request_move(tabs.strip).expect("a request");
            tabs.both();
        }
        tabs.answer();
        assert_eq!(tabs.output_of(id), Some(monitor), "{case}");
        tabs.fixture.pointer_by(30.0, 20.0);
        tabs.both();
        assert_eq!(tabs.output_of(id), Some(monitor), "{case}, moved");
        tabs.release();
        tabs.answer();
        assert_eq!(tabs.output_of(id), Some(monitor), "{case}, let go");
        let entered = tabs.browser.entered_output_names(tabs.strip);
        assert_eq!(entered, ["fixture-1"], "{case}");
    }
}

/// Nor does a drag from a monitor's window that the user has taken there already.
#[test]
fn a_drag_over_a_virtual_output_brings_no_other_window_there() {
    let mut tabs = Tabs::new();
    let monitor = tabs.fixture.output_id();
    let (other, other_id) = tabs.new_tab();
    tabs.map(other);
    tabs.place(other_id, (100.0, 100.0));
    let (_, made) = tabs.come();
    let drag = tabs.drag();
    tabs.move_onto(made, (300.0, 200.0));
    tabs.attach(&drag, other);
    assert_eq!(tabs.output_of(other_id), Some(monitor));
    tabs.fixture.pointer_by(10.0, 10.0);
    tabs.release();
    assert_eq!(tabs.output_of(other_id), Some(monitor));
}

/// While an agent works, a tab that the user drags out of a window where a program had put the
/// pointer stays on the monitor, though the user had the pointer on a virtual output before.
#[test]
fn a_tab_taken_out_where_a_program_put_the_pointer_stays_on_the_monitor() {
    let mut tabs = Tabs::new();
    let monitor = tabs.fixture.output_id();
    let (_, made) = tabs.come();
    let agents = Scope::Window(tabs.target_id);
    let state = tabs.fixture.state_mut();
    let peer = state.agent_connect(200).expect("an agent");
    state.agent_propose(peer, agents).expect("asked");
    let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    tabs.move_onto(made, (300.0, 200.0));
    let state = tabs.fixture.state_mut();
    state.warp_cursor(Point::new(PRESS.0, PRESS.1));
    assert_eq!(state.pointer_output(), Some(monitor), "put there");
    tabs.fixture.button(BTN_LEFT, true);
    tabs.both();
    tabs.start();
    let (tab, id) = tabs.new_tab();
    tabs.attach(&drag, tab);
    tabs.map(tab);
    assert!(tabs.is_carried(id));
    for by in [1.0, 40.0] {
        tabs.fixture.pointer_by(by, 0.0);
        tabs.both();
        let on = tabs.fixture.state().pointer_output();
        assert_eq!((on, tabs.output_of(id)), (Some(monitor), Some(monitor)));
    }
    tabs.release();
    assert_eq!(tabs.output_of(id), Some(monitor), "let go");
    assert_eq!(tabs.browser.entered_output_names(tab), ["fixture-1"]);
}

/// The client asks for the move of a shared window as the user has pushed the pointer off its
/// output: the window goes on from under the pointer, at a drop at once as well.
#[test]
fn a_shared_window_pushed_off_its_output_before_its_move_is_under_the_pointer() {
    for moves_on in [true, false] {
        let mut tabs = Tabs::new();
        let monitor = tabs.fixture.output_id();
        let (_, made) = tabs.come();
        tabs.press_shared(made);
        tabs.fixture.pointer_by(-3000.0, 0.0);
        tabs.both();
        assert!(tabs.fixture.state().shows_pointer(monitor));
        tabs.browser.request_move(tabs.strip).expect("a request");
        tabs.both();
        if moves_on {
            tabs.fixture.pointer_by(-300.0, 30.0);
            tabs.both();
        }
        assert_eq!(tabs.output_of(tabs.strip_id), Some(monitor));
        let (at, corner) = (
            tabs.fixture.state().pointer_location(),
            tabs.rect(tabs.strip_id).origin(),
        );
        let held = (at.x() - corner.x(), at.y() - corner.y());
        assert!((held.0 - PRESS.0).abs() < 1.0 && (held.1 - PRESS.1).abs() < 1.0);
        tabs.release();
        assert_eq!(tabs.output_of(tabs.strip_id), Some(monitor));
    }
}

/// A window that may not go where its drag is let go does not go there as it maps later, the user
/// having pressed again meanwhile.
#[test]
fn a_window_that_may_not_land_at_the_drop_does_not_land_later() {
    let mut tabs = Tabs::new();
    let monitor = tabs.fixture.output_id();
    let (other, other_id) = tabs.new_tab();
    tabs.map(other);
    tabs.place(other_id, (100.0, 100.0));
    let (_, made) = tabs.come();
    let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
    tabs.press_shared(made);
    tabs.start();
    tabs.browser.unmap(other).expect("unmapped");
    tabs.both();
    tabs.attach(&drag, other);
    tabs.release();
    tabs.fixture.button(BTN_LEFT, true);
    tabs.both();
    let configured = tabs.browser.ack_configure_and_attach(other);
    configured.expect("configured");
    tabs.both();
    assert_eq!(tabs.output_of(other_id), Some(monitor));
    assert_eq!(tabs.browser.entered_output_names(other), ["fixture-1"]);
    tabs.fixture.button(BTN_LEFT, false);
}

/// The client has a shared window go with the pointer once that is off the shared output, and only
/// then takes a size it was asked for there: the window is where the pointer has it.
#[test]
fn a_window_that_waits_for_a_size_is_where_its_client_has_it_carried() {
    for drags in [true, false] {
        let mut tabs = Tabs::new();
        let monitor = tabs.fixture.output_id();
        let (_, made) = tabs.come();
        let id = tabs.strip_id;
        let drag = tabs.browser.prepare_toplevel_drag(MIME).expect("a drag");
        tabs.press_shared(made);
        if drags {
            tabs.start();
        }
        let state = tabs.fixture.state_mut();
        state.resize_window(id, (200.0, 150.0)).expect("asked");
        tabs.move_onto(monitor, (300.0, 200.0));
        if drags {
            tabs.attach(&drag, tabs.strip);
        } else {
            tabs.browser.request_move(tabs.strip).expect("a request");
            tabs.both();
        }
        assert_eq!(tabs.output_of(id), Some(monitor), "drags: {drags}");
        let there = tabs.rect(id).origin();

        tabs.answer();

        assert_eq!(tabs.output_of(id), Some(monitor), "drags: {drags}");
        assert_eq!(tabs.rect(id).origin(), there, "drags: {drags}");
        tabs.release();
        assert_eq!(tabs.rect(id).origin(), there, "drags: {drags}, let go");
    }
}

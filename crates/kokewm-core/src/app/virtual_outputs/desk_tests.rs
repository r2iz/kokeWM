// SPDX-License-Identifier: GPL-3.0-or-later
//! The desk with virtual outputs (ADR-051), without a renderer: the monitors and what is on
//! them stay as they are when one comes and goes, its windows come back into the workspace a
//! monitor shows, the pointer gets there only on purpose, and nothing takes one for a monitor.

use std::collections::BTreeSet;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect};
use koke_policy::contract::{self, Command, GroupDecl, HeadIdentity};
use koke_policy::session::PROTOCOL_VERSION;
use smithay::desktop::layer_map_for_output;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::{VirtualId, mode};
use crate::app::State;
use crate::app::agent::Scope;
use crate::app::census_keys::OUTPUT_GLOBALS;
use crate::app::outputs::OutputEntry;
use crate::app::policy::bridge::Effect;
use crate::app::shell::heads::served::outputs_snapshot;
use crate::assert_census_eq;
use crate::config::parse;
use crate::input::binding::Crossing;
use crate::input::{InputEvent, OutputId};
use crate::output::configure::HeadId;
use crate::testkit::client::{LayerSpec, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{KEY_A, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::groups::GroupId;
use crate::wm::ops::WmOp;

/// The name of the first virtual output.
pub(super) const NAME: &str = "VIRTUAL-1";

/// A virtual output of 1280x720 is wanted, and comes.
pub(super) fn come(fixture: &mut Fixture) -> (VirtualId, OutputId) {
    let mode = mode(1280, 720, 60).expect("a mode");
    let of = fixture.state_mut().want_virtual_output(mode).expect("room");
    let ids = fixture.follow_virtual_outputs();
    (of, *ids.last().expect("an output"))
}

pub(super) fn go(fixture: &mut Fixture, of: VirtualId) {
    fixture.state_mut().drop_virtual_output(of);
    fixture.follow_virtual_outputs();
}

/// A client with a window at (`x`, `y`) on the desktop.
pub(super) fn window_at(fixture: &mut Fixture, x: f64, y: f64) -> (TestClient, WindowId) {
    let mut client = fixture.connect().expect("a client");
    fixture.map_toplevel(&mut client).expect("a toplevel");
    let id = fixture.state().windows().focus().expect("a window");
    let size = rect_of(fixture, id).size();
    let rect = Rect::new(Point::new(x, y), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
    (client, id)
}

pub(super) fn rect_of(fixture: &Fixture, id: WindowId) -> Rect<f64, GlobalLogical> {
    fixture.state().windows().rect(id).expect("placed")
}

pub(super) fn area(fixture: &Fixture, id: OutputId) -> Rect<f64, GlobalLogical> {
    let frame = fixture.state().output_frame(id).expect("an output");
    frame.logical_rect().to_f64()
}

pub(super) fn holds(area: Rect<f64, GlobalLogical>, window: Rect<f64, GlobalLogical>) -> bool {
    area.contains_point(window.origin())
        && area.right() >= window.right()
        && area.bottom() >= window.bottom()
}

/// Window `id` is sent to the virtual output that came last.
pub(super) fn send(fixture: &mut Fixture, id: WindowId) {
    let state = fixture.state_mut();
    let virtuals = state.outputs.iter().filter(|(_, entry)| entry.is_virtual);
    let (_, last) = virtuals.last().expect("a virtual output");
    let name = last.output.name();
    state.send_window(id, None, Some(&name)).expect("sent");
}

/// The policy declares the workspaces `own` of the monitor and `shared` of the next virtual output.
pub(super) fn declare_workspaces(fixture: &mut Fixture, own: [GroupId; 2], shared: GroupId) {
    let of = |id: GroupId, connector: &str| GroupDecl {
        id: contract::GroupId(id.0),
        name: String::new(),
        output: Some(HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: connector.into(),
        }),
        cell: None,
    };
    let own = own.map(|id| of(id, "fixture-1"));
    let groups = own.into_iter().chain([of(shared, NAME)]).collect();
    let declare = vec![Command::DeclareGroups(groups)];
    fixture
        .state_mut()
        .apply_commands(declare, PROTOCOL_VERSION);
}

fn monitors(fixture: &Fixture) -> Vec<(OutputId, OutputFrame)> {
    let monitors = fixture.state().outputs.monitors();
    monitors.map(|(id, entry)| (id, entry.frame)).collect()
}

/// One that comes and goes moves no monitor and no window; a window sent to it comes back onto
/// a monitor, remembers it as no home, and does not follow the next one of its name.
#[test]
fn the_windows_sent_to_a_virtual_output_come_back() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (_one, stays) = window_at(&mut fixture, 200.0, 100.0);
    let (_two, sent) = window_at(&mut fixture, 1500.0, 300.0);
    let before = (monitors(&fixture), rect_of(&fixture, stays));

    let (of, made) = come(&mut fixture);
    assert_eq!((monitors(&fixture), rect_of(&fixture, stays)), before);
    send(&mut fixture, sent);
    assert_eq!(fixture.state().windows().output_of(sent), Some(made));
    let there = rect_of(&fixture, sent);
    assert!(holds(area(&fixture, made), there), "{there:?}");

    go(&mut fixture, of);
    assert_eq!((monitors(&fixture), rect_of(&fixture, stays)), before);
    let on = fixture
        .state()
        .windows()
        .output_of(sent)
        .expect("an output");
    let back = rect_of(&fixture, sent);
    assert!(holds(area(&fixture, on), back), "{back:?}");
    assert!(fixture.state().windows().home(sent).is_none());

    let (_, next) = come(&mut fixture);
    assert_ne!(next, made);
    assert_eq!(rect_of(&fixture, sent), back, "not taken there again");
}

/// A window that comes back joins the workspace the monitor shows: it is neither hidden nor
/// left in the workspace of an output that is gone.
#[test]
fn a_window_comes_back_into_the_workspace_that_shows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, window) = window_at(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let [first, second, virtual_one] = [1, 2, 9].map(GroupId);
    declare_workspaces(&mut fixture, [first, second], virtual_one);
    let wm = |fixture: &mut Fixture, op| fixture.state_mut().apply_effect(Effect::Wm(op));
    wm(&mut fixture, WmOp::SetGroup(window, Some(first)));
    wm(&mut fixture, WmOp::ShowGroup(monitor, Some(first)));
    let (of, made) = come(&mut fixture);
    wm(&mut fixture, WmOp::ShowGroup(made, Some(virtual_one)));
    send(&mut fixture, window);
    wm(&mut fixture, WmOp::SetGroup(window, Some(virtual_one)));
    wm(&mut fixture, WmOp::ShowGroup(monitor, Some(second)));

    go(&mut fixture, of);
    let windows = fixture.state().windows();
    assert_eq!(windows.output_of(window), Some(monitor));
    assert_eq!(windows.group(window), Some(second));
    assert_eq!(windows.shown_group(monitor), Some(second));
}

/// With no monitor left the windows wait where the last one was, not on the virtual output, and
/// go onto the next monitor; the one on the virtual output stays there.
#[test]
fn a_virtual_output_takes_no_window_of_the_last_monitor() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_one, waits) = window_at(&mut fixture, 200.0, 100.0);
    let (_two, sent) = window_at(&mut fixture, 300.0, 300.0);
    let monitor = fixture.output_id();
    let frame = fixture.state().output_frame(monitor).expect("a frame");
    let (_, made) = come(&mut fixture);
    send(&mut fixture, sent);
    let before = [waits, sent].map(|id| rect_of(&fixture, id));

    assert!(fixture.state_mut().remove_output(monitor));
    fixture.follow_virtual_outputs();
    assert_eq!([waits, sent].map(|id| rect_of(&fixture, id)), before);

    let next = fixture.plug_output("fixture-2", frame, HeadId(7));
    let windows = fixture.state().windows();
    assert_eq!(windows.output_of(waits), Some(next));
    assert_eq!(windows.output_of(sent), Some(made));
    assert_eq!([waits, sent].map(|id| rect_of(&fixture, id)), before);
}

/// A mouse or a tablet mapped to the desktop never leads the pointer onto it; on it, the
/// pointer stays until it is pushed over the left edge, and is on a monitor then.
#[test]
fn the_pointer_enters_only_on_purpose_and_leaves_at_the_left() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, _window) = window_at(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let (of, made) = come(&mut fixture);
    let there = area(&fixture, made);
    fixture.pointer_at(600.0, 400.0);
    for _ in 0..40 {
        fixture.pointer_by(1000.0, 0.0);
    }
    assert_eq!(fixture.state().pointer_output(), Some(monitor));

    let cross = |fixture: &mut Fixture| {
        fixture.state_mut().cross_on_a_binding(Crossing::Pointer);
        fixture.state().pointer_output()
    };
    assert_eq!(cross(&mut fixture), Some(made));
    for (dx, dy) in [(5000.0, 0.0), (0.0, 5000.0), (0.0, -5000.0), (-100.0, 0.0)] {
        fixture.pointer_by(dx, dy);
        assert_eq!(fixture.state().pointer_output(), Some(made), "({dx}, {dy})");
    }
    fixture.pointer_by(-there.width() - 100.0, 0.0);
    assert_eq!(fixture.state().pointer_output(), Some(monitor), "out");

    assert_eq!(cross(&mut fixture), Some(made));
    assert_eq!(cross(&mut fixture), Some(monitor), "and back");
    assert_eq!(cross(&mut fixture), Some(made));
    go(&mut fixture, of);
    fixture.pointer_by(1.0, 0.0);
    assert_eq!(fixture.state().pointer_output(), Some(monitor), "it went");
    assert_eq!(cross(&mut fixture), Some(monitor), "nowhere to go");
}

/// While an agent works the user's mouse goes on from where the user had it, and not from
/// where something else took the pointer: their own key takes it along.
#[test]
fn the_mouse_goes_on_from_where_the_users_own_key_took_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, window) = window_at(&mut fixture, 100.0, 100.0);
    let (_, made) = come(&mut fixture);
    let config = "[bindings]\n'Super+A' = 'pointer-to-virtual-output'";
    fixture.use_config(parse(config).expect("valid"));
    let state = fixture.state_mut();
    let peer = state.agent_connect(200).expect("an agent");
    (state.agent_propose(peer, Scope::Window(window))).expect("asked");
    assert!(state.agent_controls());

    fixture.pointer_at(600.0, 400.0);
    fixture.pointer_by(1.0, 0.0);
    fixture.key(KEY_LEFTMETA, true);
    fixture.key(KEY_A, true);
    fixture.key(KEY_A, false);
    fixture.key(KEY_LEFTMETA, false);
    assert_eq!(fixture.state().pointer_output(), Some(made));
    fixture.pointer_by(10.0, 0.0);
    assert_eq!(fixture.state().pointer_output(), Some(made), "it goes on");

    fixture.state_mut().warp_cursor(Point::new(600.0, 400.0));
    assert_ne!(fixture.state().pointer_output(), Some(made), "the policy's");
    fixture.pointer_by(1.0, 0.0);
    assert_eq!(fixture.state().pointer_output(), Some(made), "the user's");
}

/// Fingers mapped to one stay with the clients: neither the cube nor the expo opens there.
#[test]
fn no_gesture_of_a_screen_opens_an_overview_on_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    let monitor = fixture.output_id();
    let (_, made) = come(&mut fixture);
    let groups = [(1, "fixture-1"), (2, "fixture-1"), (3, NAME), (4, NAME)];
    let groups = groups.map(|(id, connector)| GroupDecl {
        id: contract::GroupId(id),
        name: String::new(),
        output: Some(HeadIdentity {
            make: String::new(),
            model: String::new(),
            serial: String::new(),
            connector: connector.into(),
        }),
        cell: Some(contract::GridCell {
            column: (id - 1) % 2,
            row: 0,
        }),
    });
    let state = fixture.state_mut();
    state.apply_commands(
        vec![Command::DeclareGroups(groups.into())],
        PROTOCOL_VERSION,
    );
    for (output, shown) in [(monitor, 1), (made, 3)] {
        state.apply_effect(Effect::Wm(WmOp::ShowGroup(output, Some(GroupId(shown)))));
        let row = state.windows().group_row(output).expect("a row");
        assert_eq!(row.0.len(), 2, "{output:?}");
    }
    let could =
        |state: &mut State, on| (state.pad_cube_could_open(on), state.pad_expo_could_open(on));
    assert_eq!(could(state, monitor), (true, true));
    assert_eq!(could(state, made), (false, false));
}

/// What names a point of it (a device mapped to it, a remote desktop) puts the pointer there.
#[test]
fn a_device_mapped_to_a_virtual_output_points_there() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_, made) = come(&mut fixture);
    fixture.inject(InputEvent::PointerMotionAbsolute {
        output: made,
        at: Point::new(10.0, 20.0),
        time_us: 1,
    });
    assert_eq!(fixture.state().pointer_output(), Some(made));
}

/// The binding takes the focused window over and back.
#[test]
fn a_binding_takes_the_focused_window_over_and_back() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_app, window) = window_at(&mut fixture, 100.0, 100.0);
    let monitor = fixture.output_id();
    let cross = |fixture: &mut Fixture| {
        fixture.state_mut().cross_on_a_binding(Crossing::Window);
        fixture.state().windows().output_of(window)
    };
    assert_eq!(cross(&mut fixture), Some(monitor), "no virtual output");
    let (_, made) = come(&mut fixture);
    assert_eq!(cross(&mut fixture), Some(made));
    assert_eq!(cross(&mut fixture), Some(monitor));
}

/// With the pointer and the focus on it, what opens without saying where opens on a monitor all
/// the same, where the others do not see it: a window, a panel, an overview of every window.
#[test]
fn nothing_opens_on_a_virtual_output_unasked() {
    let mut fixture = Fixture::new().expect("a fixture");
    let monitor = fixture.output_id();
    let (mut app, shared) = window_at(&mut fixture, 100.0, 100.0);
    let (_, made) = come(&mut fixture);
    send(&mut fixture, shared);
    fixture.pointer_at(600.0, 400.0);
    fixture.state_mut().cross_on_a_binding(Crossing::Pointer);
    let state = fixture.state();
    assert_eq!(state.pointer_output(), Some(made));
    assert_eq!(state.windows().focus(), Some(shared));
    assert_eq!(state.overview_monitor(), Some(monitor));
    assert_eq!(state.pointer_monitor(), None);

    let panel = LayerSpec::top_panel(Layer::Top, 30);
    app.create_layer_surface(&panel).expect("a panel");
    fixture.roundtrip(&mut app).expect("a roundtrip");
    let layers = |id| {
        let output = &fixture.state().outputs.get(id).expect("it").output;
        layer_map_for_output(output).len()
    };
    assert_eq!((layers(monitor), layers(made)), (1, 0));

    fixture.map_toplevel(&mut app).expect("a toplevel");
    let windows = fixture.state().windows();
    let new = windows.focus().expect("a window");
    assert_ne!(new, shared);
    assert_eq!(windows.output_of(new), Some(monitor));
}

/// Nothing that sets the monitors up is told of it, and it is where nobody put anything of no
/// default.
#[test]
fn a_virtual_output_is_no_head_and_no_default() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (_, made) = come(&mut fixture);
    let outputs = &fixture.state().outputs;
    let names = |entry: &OutputEntry| entry.identity.connector.clone();
    assert_eq!(outputs.first().map(names).as_deref(), Some("fixture-1"));
    assert!(outputs.get(made).is_some_and(|entry| entry.is_virtual));
    let heads = outputs_snapshot(outputs);
    let heads: Vec<&str> = heads
        .heads()
        .iter()
        .map(|h| h.identity.connector.as_str())
        .collect();
    assert_eq!(heads, ["fixture-1"]);
}

/// Coming and going over and over keeps nothing, though no name is used again: neither what is
/// counted, nor a virtual output that went.
#[test]
fn virtual_outputs_that_come_and_go_keep_nothing() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, window) = window_at(&mut fixture, 100.0, 100.0);
    let mut names = BTreeSet::new();
    let mut cycle = |fixture: &mut Fixture| {
        let (of, made) = come(fixture);
        let entry = fixture.state().outputs.get(made).expect("it");
        assert!(names.insert(entry.identity.connector.clone()));
        send(fixture, window);
        // The fixture's globals go at once: the client has bound this one by then.
        fixture.settle(&mut [&mut app]).expect("settled");
        go(fixture, of);
        fixture.roundtrip(&mut app).expect("a roundtrip");
    };
    cycle(&mut fixture);
    let base = fixture.census();
    for _ in 0..50 {
        cycle(&mut fixture);
    }
    assert_census_eq!(base, fixture.census());
    assert_eq!(fixture.census().count(OUTPUT_GLOBALS), 0, "the runtime's");
    assert_eq!(fixture.state().outputs.iter().count(), 1);
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m6-plan W3, W4; 4.4 and 4.4a's rows; 付録 C の C-02–C-04, C-36): taskbars bound to
//! wlr-foreign-toplevel at versions 1–3 on the fixture, told the toplevels and their changes
//! on the wire, asking things of them (FloatingPolicy answers at once: the decision point's
//! own rows are `app::policy::tests::tier3`'s), the objects' lifetimes, and the rectangles a
//! minimize squeezes into.

use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_policy::contract::{Command, GroupDecl, GroupId, PolicyOutputId, PolicyWindowId};
use koke_time::{Clock as _, MonoTime};
use tracing::Level;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use crate::app::activation::Outcome;
use crate::app::census_keys::SHELL_TOPLEVEL_HANDLES;
use crate::app::clock::MonotonicClock;
use crate::fx::TransitionDefaults;
use crate::input::OutputId;
use crate::testkit::client::{
    ClientLayerSurface, ClientSurface, ClientTaskbar, ClientToplevel, LayerSpec, RectangleOn,
    ShmContents, TaskbarEvent, TaskbarRequest, TaskbarToplevel, TestClient,
};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::KEY_A;
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;

const MAXIMIZED: u32 = 0;
const MINIMIZED: u32 = 1;
const ACTIVATED: u32 = 2;
const FULLSCREEN: u32 = 3;

fn settle(fixture: &mut Fixture, clients: &mut [&mut TestClient]) {
    fixture.settle(clients).expect("settled");
}

/// A client with a window mapped as `app_id` titled `title`.
fn titled(fixture: &mut Fixture, app_id: &str, title: &str) -> (TestClient, ClientToplevel) {
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |client, toplevel| {
            client.set_app_id(toplevel, app_id)?;
            client.set_title(toplevel, title)
        })
        .expect("a window");
    (client, toplevel)
}

/// A client that bound the manager at `version`.
fn taskbar(fixture: &mut Fixture, version: u32) -> (TestClient, ClientTaskbar) {
    let mut client = fixture.connect().expect("a taskbar");
    let bar = client.bind_taskbar(version).expect("the manager");
    settle(fixture, &mut [&mut client]);
    (client, bar)
}

/// The windows, in the order they mapped.
fn windows(fixture: &Fixture) -> Vec<WindowId> {
    let mut ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    ids.sort();
    ids
}

fn minimized(fixture: &Fixture, id: WindowId) -> bool {
    fixture
        .state()
        .windows()
        .world()
        .windows
        .iter()
        .any(|w| w.id == id && w.minimized)
}

fn focus(fixture: &Fixture) -> Option<WindowId> {
    fixture.state().windows().world().focus
}

fn policy_window(id: WindowId) -> PolicyWindowId {
    let (index, generation) = id.parts();
    PolicyWindowId { index, generation }
}

fn told(title: &str, outputs: &[&str], state: &[u32], dones: usize) -> TaskbarToplevel {
    TaskbarToplevel {
        title: title.into(),
        app_id: "foot".into(),
        outputs: outputs.iter().map(|&o| o.to_owned()).collect(),
        state: state.to_vec(),
        parent: None,
        dones,
        closed: false,
    }
}

// --- 4.4's rows. ---

/// A taskbar that binds is told every toplevel: title, app_id, its output, its state, a
/// dialog's parent (whose handle comes first though it mapped last), and `done`.
#[test]
fn table_bind_tells_every_toplevel_with_parents_first() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, dialog) = titled(&mut fixture, "foot", "dialog");
    let main = fixture
        .map_toplevel_with(&mut app, ShmContents::Zero, |client, toplevel| {
            client.set_app_id(toplevel, "foot")?;
            client.set_title(toplevel, "main")
        })
        .expect("a window");
    app.set_parent(dialog, main).expect("a parent");
    app.commit(dialog).expect("a commit");
    let (mut other, _) = titled(&mut fixture, "foot", "other");
    settle(&mut fixture, &mut [&mut app, &mut other]);

    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    let told_now = bar_client.taskbar_toplevels(bar);
    let titles: Vec<&str> = told_now.iter().map(|t| t.title.as_str()).collect();
    assert_eq!(titles, ["main", "dialog", "other"], "the parent first");
    assert_eq!(told_now[1].parent, Some(0));
    assert_eq!(told_now[0].parent, None);
    for t in &told_now {
        assert_eq!((t.app_id.as_str(), t.dones), ("foot", 1));
        assert_eq!(t.outputs, ["fixture-1"]);
    }
    // The newest window has the focus.
    assert_eq!(told_now[2].state, [ACTIVATED]);
    let events = bar_client.taskbar_events(bar);
    assert_eq!(
        events[..7],
        [
            TaskbarEvent::Toplevel(0),
            TaskbarEvent::Title(0, "main".into()),
            TaskbarEvent::AppId(0, "foot".into()),
            TaskbarEvent::OutputEnter(0, "fixture-1".into()),
            TaskbarEvent::State(0, vec![]),
            TaskbarEvent::Done(0),
            TaskbarEvent::Toplevel(1),
        ]
    );
}

/// A change of the title is told alone with `done`; a commit that changes nothing sends
/// nothing; a toplevel mapped later is told.
#[test]
fn table_a_title_change_tells_the_title_and_done_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    let (mut app, toplevel) = titled(&mut fixture, "foot", "one");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(
        bar_client.taskbar_toplevels(bar),
        [told("one", &["fixture-1"], &[ACTIVATED], 1)]
    );
    bar_client.clear_taskbar_events(bar);

    app.set_title(toplevel, "two").expect("a title");
    app.commit(toplevel).expect("a commit");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(
        bar_client.taskbar_events(bar),
        [TaskbarEvent::Title(0, "two".into()), TaskbarEvent::Done(0)]
    );
    app.commit(toplevel).expect("a commit");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(bar_client.taskbar_events(bar).len(), 2, "nothing more");
}

/// An unmapped toplevel is closed; its handle is Inert: an activate of it does nothing, nor
/// does a rectangle of a negative size raise an error; the same window mapped again is a new
/// handle.
#[test]
fn table_closed_then_its_requests_are_ignored() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel) = titled(&mut fixture, "foot", "one");
    let (mut other, _) = titled(&mut fixture, "foot", "two");
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    let [_, second] = windows(&fixture)[..] else {
        panic!("two windows");
    };
    assert_eq!(focus(&fixture), Some(second));

    app.unmap(toplevel).expect("unmapped");
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    assert!(bar_client.taskbar_toplevels(bar)[0].closed);
    assert_eq!(
        bar_client.taskbar_events(bar).last(),
        Some(&TaskbarEvent::Closed(0))
    );

    fixture.roundtrip(&mut app).expect("a roundtrip");
    app.ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("mapped again");
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    let first_again = *windows(&fixture).iter().find(|&&w| w != second).unwrap();
    let events = bar_client.taskbar_events(bar);
    assert!(events.contains(&TaskbarEvent::Toplevel(2)), "a new handle");

    // The closed handle's requests do nothing.
    let surface = bar_client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30))
        .expect("a surface");
    bar_client
        .taskbar_request(bar, 0, TaskbarRequest::SetMinimized)
        .expect("a request");
    bar_client
        .taskbar_request(
            bar,
            0,
            TaskbarRequest::SetRectangle {
                on: RectangleOn::Layer(surface),
                x: 0,
                y: 0,
                width: -1,
                height: 4,
            },
        )
        .expect("a request");
    fixture
        .roundtrip(&mut bar_client)
        .expect("no protocol error");
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    assert!(!minimized(&fixture, first_again));
}

/// A rectangle of a negative size on a Live handle is `invalid_rectangle`.
#[test]
fn table_a_rectangle_of_a_negative_size_is_invalid() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel) = titled(&mut fixture, "foot", "one");
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    let _ = toplevel;
    let surface = bar_client
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 30))
        .expect("a bar");
    bar_client
        .taskbar_request(
            bar,
            0,
            TaskbarRequest::SetRectangle {
                on: RectangleOn::Layer(surface),
                x: 0,
                y: 0,
                width: 10,
                height: -1,
            },
        )
        .expect("a request");
    assert!(
        fixture.roundtrip(&mut bar_client).is_err(),
        "invalid_rectangle"
    );
}

/// A `wl_output` the taskbar binds later is entered for the toplevels on that output, with
/// `done`.
#[test]
fn table_an_output_bound_later_is_entered() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, _) = titled(&mut fixture, "foot", "one");
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    bar_client.clear_taskbar_events(bar);
    bar_client.bind_output_again(0).expect("a second wl_output");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(
        bar_client.taskbar_events(bar),
        [
            TaskbarEvent::OutputEnter(0, "fixture-1".into()),
            TaskbarEvent::Done(0)
        ]
    );
    assert_eq!(
        bar_client.taskbar_toplevels(bar)[0].outputs,
        ["fixture-1", "fixture-1"]
    );
}

/// What a taskbar asks goes the decision point's way (FloatingPolicy allows at once), and
/// the state array follows: minimize and restore, maximize and back, fullscreen and back,
/// activate, close.
#[test]
fn table_requests_change_the_window_and_the_state_follows() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, first) = titled(&mut fixture, "foot", "one");
    let (mut other, _) = titled(&mut fixture, "foot", "two");
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    let [one, two] = windows(&fixture)[..] else {
        panic!("two windows");
    };
    let ask = |fixture: &mut Fixture,
               app: &mut TestClient,
               other: &mut TestClient,
               bar_client: &mut TestClient,
               request: TaskbarRequest| {
        bar_client
            .taskbar_request(bar, 0, request)
            .expect("a request");
        for _ in 0..3 {
            settle(fixture, &mut [&mut *app, &mut *other, &mut *bar_client]);
            fixture.roundtrip(app).expect("a roundtrip");
            let _ = app.ack_configure_and_attach_shm(first, ShmContents::Zero);
        }
        settle(fixture, &mut [&mut *app, &mut *other, &mut *bar_client]);
        bar_client.taskbar_toplevels(bar)[0].state.clone()
    };
    let state = ask(
        &mut fixture,
        &mut app,
        &mut other,
        &mut bar_client,
        TaskbarRequest::SetMinimized,
    );
    assert!(minimized(&fixture, one));
    assert_eq!(state, [MINIMIZED]);
    assert_eq!(
        bar_client.taskbar_toplevels(bar)[0].outputs,
        ["fixture-1"],
        "a minimized window stays on its bar"
    );
    let state = ask(
        &mut fixture,
        &mut app,
        &mut other,
        &mut bar_client,
        TaskbarRequest::UnsetMinimized,
    );
    assert!(!minimized(&fixture, one));
    assert!(!state.contains(&MINIMIZED));
    assert_eq!(focus(&fixture), Some(one), "restored as activated");
    assert!(state.contains(&ACTIVATED), "{state:?}");

    let state = ask(
        &mut fixture,
        &mut app,
        &mut other,
        &mut bar_client,
        TaskbarRequest::SetMaximized,
    );
    assert!(state.contains(&MAXIMIZED), "{state:?}");
    let state = ask(
        &mut fixture,
        &mut app,
        &mut other,
        &mut bar_client,
        TaskbarRequest::UnsetMaximized,
    );
    assert!(!state.contains(&MAXIMIZED), "{state:?}");
    let state = ask(
        &mut fixture,
        &mut app,
        &mut other,
        &mut bar_client,
        TaskbarRequest::SetFullscreen(Some("fixture-1".into())),
    );
    assert!(state.contains(&FULLSCREEN), "{state:?}");
    let state = ask(
        &mut fixture,
        &mut app,
        &mut other,
        &mut bar_client,
        TaskbarRequest::UnsetFullscreen,
    );
    assert!(!state.contains(&FULLSCREEN), "{state:?}");

    bar_client
        .taskbar_request(bar, 1, TaskbarRequest::Activate)
        .expect("a request");
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    assert_eq!(focus(&fixture), Some(two));
    let state = ask(
        &mut fixture,
        &mut app,
        &mut other,
        &mut bar_client,
        TaskbarRequest::Activate,
    );
    assert_eq!(focus(&fixture), Some(one));
    assert!(state.contains(&ACTIVATED), "{state:?}");
    assert!(
        !bar_client.taskbar_toplevels(bar)[1]
            .state
            .contains(&ACTIVATED)
    );

    let _ = ask(
        &mut fixture,
        &mut app,
        &mut other,
        &mut bar_client,
        TaskbarRequest::Close,
    );
    assert!(app.close_requested(first));
    assert!(fixture.state().taskbar_settled());
}

/// `stop` is answered with `finished` at once; the manager makes no new handle, and the
/// handles it made are still told.
#[test]
fn table_stop_finishes_and_the_handles_live_on() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel) = titled(&mut fixture, "foot", "one");
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    bar_client.stop_taskbar(bar);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(
        bar_client.taskbar_events(bar).last(),
        Some(&TaskbarEvent::Finished)
    );
    assert_eq!(fixture.state().taskbars().counts(), (0, 1));

    let (mut later, _) = titled(&mut fixture, "foot", "later");
    app.set_title(toplevel, "two").expect("a title");
    app.commit(toplevel).expect("a commit");
    settle(&mut fixture, &mut [&mut app, &mut later, &mut bar_client]);
    let told_now = bar_client.taskbar_toplevels(bar);
    assert_eq!(told_now.len(), 1, "no new handle");
    assert_eq!(told_now[0].title, "two");
}

/// Two managers of one client are two lists; each handle destroyed is let go, and the
/// ledger is back to none when the client goes.
#[test]
fn lifetime_two_managers_of_a_client_and_the_ledger() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, _) = titled(&mut fixture, "foot", "one");
    let (mut bar_client, first) = taskbar(&mut fixture, 3);
    let second = bar_client.bind_taskbar(2).expect("a second manager");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(bar_client.taskbar_toplevels(first).len(), 1);
    assert_eq!(bar_client.taskbar_toplevels(second).len(), 1);
    assert_eq!(fixture.census().count(SHELL_TOPLEVEL_HANDLES), 2);

    bar_client
        .destroy_taskbar_handle(second, 0)
        .expect("destroyed");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(fixture.census().count(SHELL_TOPLEVEL_HANDLES), 1);
    assert_eq!(fixture.state().taskbars().counts(), (2, 1));

    fixture.disconnect(bar_client).expect("gone");
    assert_eq!(fixture.census().count(SHELL_TOPLEVEL_HANDLES), 0);
    assert_eq!(fixture.state().taskbars().counts(), (0, 0));
}

/// A dialog of a parent whose handle the client destroyed is not told that parent; the
/// parent's own closing tells its dialogs' handles null.
#[test]
fn lifetime_toplevel_handle_destroyed_is_named_as_no_parent() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, main) = titled(&mut fixture, "foot", "main");
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    let (mut watcher, watched) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut bar_client, &mut watcher]);
    bar_client
        .destroy_taskbar_handle(bar, 0)
        .expect("destroyed");
    fixture.roundtrip(&mut bar_client).expect("a roundtrip");
    fixture
        .map_toplevel_with(&mut app, ShmContents::Zero, |client, dialog| {
            client.set_parent(dialog, main)
        })
        .expect("a dialog");
    settle(&mut fixture, &mut [&mut app, &mut bar_client, &mut watcher]);
    let events = bar_client.taskbar_events(bar);
    assert!(
        !events.iter().any(|e| matches!(e, TaskbarEvent::Parent(..))),
        "{events:?}"
    );
    assert_eq!(watcher.taskbar_toplevels(watched)[1].parent, Some(0));

    app.unmap(main).expect("unmapped");
    settle(&mut fixture, &mut [&mut app, &mut bar_client, &mut watcher]);
    assert_eq!(watcher.taskbar_toplevels(watched)[1].parent, None);
}

/// Versions 1, 2 and 3 side by side: fullscreen is in the state from 2 on, the parent is told
/// from 3 on (m6-plan 4.4a's version table; C-36).
#[test]
fn version_gate_versions_1_2_and_3() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, main) = titled(&mut fixture, "foot", "main");
    app.set_fullscreen(main).expect("fullscreen");
    app.commit(main).expect("a commit");
    settle(&mut fixture, &mut [&mut app]);
    fixture.roundtrip(&mut app).expect("a roundtrip");
    app.ack_configure_and_attach_shm(main, ShmContents::Zero)
        .expect("a buffer");
    settle(&mut fixture, &mut [&mut app]);
    let mut bars: Vec<(TestClient, ClientTaskbar)> =
        (1..=3).map(|v| taskbar(&mut fixture, v)).collect();
    fixture
        .map_toplevel_with(&mut app, ShmContents::Zero, |client, dialog| {
            client.set_parent(dialog, main)
        })
        .expect("a dialog");
    let mut clients: Vec<&mut TestClient> = bars.iter_mut().map(|(c, _)| c).collect();
    clients.push(&mut app);
    settle(&mut fixture, &mut clients);
    for (version, (client, bar)) in (1..=3).zip(&bars) {
        let told_now = client.taskbar_toplevels(*bar);
        let fullscreen = told_now[0].state.contains(&FULLSCREEN);
        assert_eq!(fullscreen, version >= 2, "version {version}: {told_now:?}");
        let parents = client
            .taskbar_events(*bar)
            .iter()
            .filter(|e| matches!(e, TaskbarEvent::Parent(..)))
            .count();
        assert_eq!(parents > 0, version >= 3, "version {version}");
    }
}

/// m3-plan 3.51: what kokeWM logs of the taskbars names no title.
#[test]
fn the_logs_name_no_title() {
    const MARKER: &str = "kokewm-title-marker-9b2e";
    let mut fixture = Fixture::new().expect("a fixture");
    let ((), log) = capture(|| {
        let (mut bar_client, bar) = taskbar(&mut fixture, 3);
        let (mut app, toplevel) = titled(&mut fixture, "foot", MARKER);
        settle(&mut fixture, &mut [&mut app, &mut bar_client]);
        bar_client
            .taskbar_request(bar, 0, TaskbarRequest::SetMinimized)
            .expect("a request");
        app.set_title(toplevel, &format!("{MARKER} 2"))
            .expect("a title");
        app.commit(toplevel).expect("a commit");
        settle(&mut fixture, &mut [&mut app, &mut bar_client]);
        assert_eq!(
            bar_client.taskbar_toplevels(bar)[0].title,
            format!("{MARKER} 2")
        );
        app.unmap(toplevel).expect("unmapped");
        settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    });
    for event in log.at_or_above(Level::DEBUG) {
        assert!(
            !format!("{event:?}").contains(MARKER),
            "a title in the log: {event:?}"
        );
    }
}

/// m6-s11 2's s11-ime (WS): a bind is told at INFO as it is handled, with the global, the
/// version the client bound and its process's pid and comm (S11 tells fcitx5's bind from the
/// others' by it), never a title.
#[test]
fn a_bind_tells_the_global_its_version_and_the_clients_process() {
    const MARKER: &str = "kokewm-title-marker-5c1d";
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, _) = titled(&mut fixture, "foot", MARKER);
    settle(&mut fixture, &mut [&mut app]);
    let ((_bar_client, _bar), log) = capture(|| taskbar(&mut fixture, 2));
    let bound = log.lines("a taskbar bound");
    let [line] = &bound[..] else {
        panic!("one line a bind: {bound:?}");
    };
    assert_eq!(line.level, Level::INFO);
    assert_eq!(
        line.field("global"),
        Some("zwlr_foreign_toplevel_manager_v1")
    );
    assert_eq!(line.field("version"), Some("2"));
    assert_eq!(
        line.field("pid"),
        Some(std::process::id().to_string().as_str())
    );
    let comm = std::fs::read_to_string("/proc/self/comm").expect("our comm");
    assert_eq!(
        line.field("comm"),
        Some(format!("{:?}", comm.trim_end()).as_str())
    );
    assert!(!format!("{line:?}").contains(MARKER), "a title: {line:?}");
    // As S11's report reads it (the pid and the comm are the test process's own).
    crate::testkit::pinned_log::assert_pinned(line, &["pid", "comm"]);
}

// --- What stays on a bar and comes back from it (PR-01; C-03). ---

/// Window `id` placed at `x` on the desktop (its size kept).
fn place(fixture: &mut Fixture, id: WindowId, x: f64) {
    use crate::app::policy::bridge::Effect;
    use crate::wm::ops::WmOp;
    let size = fixture.state().windows().rect(id).expect("placed").size();
    let rect = Rect::new(Point::new(x, 100.0), size).expect("a rect");
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::Place(id, rect)));
}

/// On two outputs, a window on the right one minimized from the bar stays on the right
/// output's bar (no `output_leave`), and comes back with `unset_minimized`.
#[test]
fn a_minimized_window_stays_on_its_bar_and_unminimizes() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let (mut app, _) = titled(&mut fixture, "foot", "one");
    let id = windows(&fixture)[0];
    place(&mut fixture, id, 1400.0);
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(bar_client.taskbar_toplevels(bar)[0].outputs, ["fixture-2"]);
    bar_client.clear_taskbar_events(bar);

    bar_client
        .taskbar_request(bar, 0, TaskbarRequest::SetMinimized)
        .expect("a request");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert!(minimized(&fixture, id));
    assert!(fixture.state().windows().shown_at(id).is_none());
    let events = bar_client.taskbar_events(bar);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, TaskbarEvent::OutputLeave(..))),
        "{events:?}"
    );
    let now = &bar_client.taskbar_toplevels(bar)[0];
    assert_eq!(now.outputs, ["fixture-2"]);
    assert!(now.state.contains(&MINIMIZED));

    bar_client
        .taskbar_request(bar, 0, TaskbarRequest::UnsetMinimized)
        .expect("a request");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert!(!minimized(&fixture, id));
    assert!(fixture.state().windows().shown_at(id).is_some());
    assert_eq!(bar_client.taskbar_toplevels(bar)[0].outputs, ["fixture-2"]);
}

/// A window of a group its output does not show is on the bar (its own output's), and an
/// activate from the bar shows its group and focuses it.
#[test]
fn a_window_of_another_group_is_activated_from_the_bar() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, _) = titled(&mut fixture, "foot", "one");
    let (mut other, _) = titled(&mut fixture, "foot", "two");
    let [a, b] = windows(&fixture)[..] else {
        panic!("two windows");
    };
    let output = fixture.output_id();
    let groups = (1..=2)
        .map(|n| GroupDecl {
            id: GroupId(n),
            name: format!("{n}"),
            output: None,
            cell: None,
        })
        .collect();
    fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            Command::SetGroup {
                id: policy_window(a),
                group: Some(GroupId(1)),
            },
            Command::SetGroup {
                id: policy_window(b),
                group: Some(GroupId(2)),
            },
            Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: GroupId(1),
                transition: None,
            },
        ],
        2,
    );
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    assert!(fixture.state().windows().shown_at(b).is_none(), "hidden");
    let told_now = bar_client.taskbar_toplevels(bar);
    assert_eq!(
        told_now[1].outputs,
        ["fixture-1"],
        "on its bar while hidden"
    );
    assert!(
        !told_now[1].state.contains(&MINIMIZED),
        "a hidden window is no minimized one"
    );

    bar_client
        .taskbar_request(bar, 1, TaskbarRequest::Activate)
        .expect("a request");
    settle(&mut fixture, &mut [&mut app, &mut other, &mut bar_client]);
    assert!(
        fixture.state().windows().shown_at(b).is_some(),
        "its group shows"
    );
    assert!(fixture.state().windows().shown_at(a).is_none());
    assert_eq!(focus(&fixture), Some(b));
    assert!(
        bar_client.taskbar_toplevels(bar)[1]
            .state
            .contains(&ACTIVATED)
    );
}

// --- waybar's restore of a minimized window (judgment-log 148, KW1). ---

fn front(fixture: &Fixture) -> WindowId {
    fixture.state().windows().world().stack[0]
}

fn shown(fixture: &Fixture, id: WindowId) -> bool {
    fixture.state().windows().shown_at(id).is_some()
}

fn bar_state(bar_client: &TestClient, bar: ClientTaskbar, index: usize) -> Vec<u32> {
    bar_client.taskbar_toplevels(bar)[index].state.clone()
}

fn outcomes(fixture: &Fixture) -> Vec<Outcome> {
    fixture
        .state()
        .activation_outcomes()
        .iter()
        .map(|&(_, outcome)| outcome)
        .collect()
}

/// What waybar 0.16's `minimize-raise` sends for a click on the button of the `index`th
/// toplevel: `unset_minimized` for a minimized one, `set_minimized` for the activated one,
/// `activate` otherwise (the investigation of 2026-12-06).
fn waybar_click(bar_client: &mut TestClient, bar: ClientTaskbar, index: usize) -> TaskbarRequest {
    let state = bar_state(bar_client, bar, index);
    let request = if state.contains(&MINIMIZED) {
        TaskbarRequest::UnsetMinimized
    } else if state.contains(&ACTIVATED) {
        TaskbarRequest::SetMinimized
    } else {
        TaskbarRequest::Activate
    };
    bar_client
        .taskbar_request(bar, index, request.clone())
        .expect("a request");
    request
}

/// Two windows, `a` then `b` (which has the focus), and a bar at version 3 (waybar's).
struct Desk {
    fixture: Fixture,
    app_a: TestClient,
    app_b: TestClient,
    bar_client: TestClient,
    bar: ClientTaskbar,
    wa: ClientToplevel,
    wb: ClientToplevel,
    a: WindowId,
    b: WindowId,
}

impl Desk {
    fn new() -> Self {
        let mut fixture = Fixture::new().expect("a fixture");
        let (app_a, wa) = titled(&mut fixture, "foot", "a");
        let (app_b, wb) = titled(&mut fixture, "foot", "b");
        let [a, b] = windows(&fixture)[..] else {
            panic!("two windows");
        };
        let (bar_client, bar) = taskbar(&mut fixture, 3);
        let mut desk = Self {
            fixture,
            app_a,
            app_b,
            bar_client,
            bar,
            wa,
            wb,
            a,
            b,
        };
        desk.settle();
        assert_eq!(focus(&desk.fixture), Some(b));
        desk
    }

    fn settle(&mut self) {
        settle(
            &mut self.fixture,
            &mut [&mut self.app_a, &mut self.app_b, &mut self.bar_client],
        );
    }

    /// A waybar click on b's button, which sends `expected`.
    fn click_b(&mut self, expected: TaskbarRequest) {
        let sent = waybar_click(&mut self.bar_client, self.bar, 1);
        assert_eq!(sent, expected);
        self.settle();
    }
}

/// The user's report (2026-12-06): waybar's click on the button of a minimized window sends
/// `unset_minimized` alone; the window comes back in front with the focus and the keyboard,
/// and the bar shows it activated, so that one click does it (the restore goes the activate
/// way: judgment-log 148).
#[test]
fn waybars_restore_of_a_minimized_window_focuses_it() {
    let mut d = Desk::new();
    d.click_b(TaskbarRequest::SetMinimized);
    assert!(minimized(&d.fixture, d.b));
    assert_eq!(focus(&d.fixture), Some(d.a));

    d.click_b(TaskbarRequest::UnsetMinimized);

    assert_eq!(focus(&d.fixture), Some(d.b));
    assert!(!minimized(&d.fixture, d.b));
    assert_eq!(front(&d.fixture), d.b);
    assert!(d.app_b.is_activated(d.wb));
    assert_eq!(
        d.app_b.keyboard_focus(),
        Some(ClientSurface::Toplevel(d.wb))
    );
    assert!(!d.app_a.is_activated(d.wa));
    assert_eq!(bar_state(&d.bar_client, d.bar, 1), [ACTIVATED]);
    assert_eq!(outcomes(&d.fixture).last(), Some(&Outcome::Activated));
}

/// One window alone: minimized from the bar, no window has the focus; restored from the
/// bar, it has it again.
#[test]
fn the_restore_of_the_only_window_focuses_it() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (mut app, toplevel) = titled(&mut fixture, "foot", "only");
    let [id] = windows(&fixture)[..] else {
        panic!("one window");
    };
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    let sent = waybar_click(&mut bar_client, bar, 0);
    assert_eq!(sent, TaskbarRequest::SetMinimized);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(focus(&fixture), None);

    let sent = waybar_click(&mut bar_client, bar, 0);
    assert_eq!(sent, TaskbarRequest::UnsetMinimized);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);

    assert_eq!(focus(&fixture), Some(id));
    assert!(shown(&fixture, id));
    assert!(app.is_activated(toplevel));
    assert_eq!(
        app.keyboard_focus(),
        Some(ClientSurface::Toplevel(toplevel))
    );
    assert_eq!(bar_state(&bar_client, bar, 0), [ACTIVATED]);
}

/// The user minimizes b from the bar, clicks a (raised and focused), then restores b from
/// the bar: b comes to the front with the focus, not back behind a.
#[test]
fn a_window_restored_after_another_was_clicked_comes_to_the_front_with_the_focus() {
    let mut d = Desk::new();
    d.click_b(TaskbarRequest::SetMinimized);
    let rect = d.fixture.state().windows().rect(d.a).expect("a's frame");
    d.fixture.click(
        rect.left() + rect.width() / 2.0,
        rect.top() + rect.height() / 2.0,
    );
    d.settle();
    assert_eq!(focus(&d.fixture), Some(d.a));

    d.click_b(TaskbarRequest::UnsetMinimized);

    assert_eq!((front(&d.fixture), focus(&d.fixture)), (d.b, Some(d.b)));
    assert!(d.app_b.is_activated(d.wb));
}

/// The user's answer 「そのワークスペースへ切り替える (Recommended)」 (judgment-log 148): b is
/// minimized in workspace 2, the user switched to workspace 1 and works in a; the bar's
/// restore of b switches to workspace 2 and focuses b, as the bar's activate does.
#[test]
fn a_restore_into_a_workspace_not_shown_switches_to_it() {
    let mut d = Desk::new();
    let output = PolicyOutputId(d.fixture.output_id().0);
    let groups = (1..=2)
        .map(|n| GroupDecl {
            id: GroupId(n),
            name: format!("{n}"),
            output: None,
            cell: None,
        })
        .collect();
    let (a, b) = (d.a, d.b);
    d.fixture.state_mut().apply_commands(
        vec![
            Command::DeclareGroups(groups),
            Command::SetGroup {
                id: policy_window(a),
                group: Some(GroupId(1)),
            },
            Command::SetGroup {
                id: policy_window(b),
                group: Some(GroupId(2)),
            },
            Command::ActivateGroup {
                output,
                group: GroupId(2),
                transition: None,
            },
        ],
        2,
    );
    d.settle();
    assert!(shown(&d.fixture, b));
    d.click_b(TaskbarRequest::SetMinimized);
    d.fixture.state_mut().apply_commands(
        vec![
            Command::ActivateGroup {
                output,
                group: GroupId(1),
                transition: None,
            },
            Command::Focus {
                id: policy_window(a),
            },
        ],
        2,
    );
    d.settle();
    assert!(minimized(&d.fixture, b));
    assert_eq!(focus(&d.fixture), Some(a));

    d.click_b(TaskbarRequest::UnsetMinimized);

    assert_eq!((shown(&d.fixture, b), focus(&d.fixture)), (true, Some(b)));
    assert!(!shown(&d.fixture, a), "workspace 2 shows instead of 1");
    assert!(!minimized(&d.fixture, b));
    assert!(d.app_b.is_activated(d.wb));
}

/// J-3369 for a restore: typing into a holds off a client's activation for a second, but not
/// the bar's restore, which the user clicked.
#[test]
fn typing_does_not_hold_off_a_taskbars_restore() {
    let mut d = Desk::new();
    d.click_b(TaskbarRequest::SetMinimized);
    assert_eq!(focus(&d.fixture), Some(d.a));
    d.fixture.key(KEY_A, true);
    d.fixture.key(KEY_A, false);
    d.settle();

    d.click_b(TaskbarRequest::UnsetMinimized);

    assert_eq!(focus(&d.fixture), Some(d.b));
    assert!(d.app_b.is_activated(d.wb));
}

/// Row 0c: a restore of a window that is not minimized changes nothing: no focus, no raise,
/// no activation.
#[test]
fn a_restore_of_a_window_that_is_not_minimized_changes_nothing() {
    let mut d = Desk::new();
    let stack = d.fixture.state().windows().world().stack;
    let before = outcomes(&d.fixture);

    d.bar_client
        .taskbar_request(d.bar, 0, TaskbarRequest::UnsetMinimized)
        .expect("a request");
    d.settle();

    assert_eq!(focus(&d.fixture), Some(d.b));
    assert_eq!(d.fixture.state().windows().world().stack, stack);
    assert_eq!(outcomes(&d.fixture), before);
    assert!(!d.app_a.is_activated(d.wa));
    assert!(d.fixture.state().taskbar_settled());
}

/// A window minimized on the right output, which then goes: its handle leaves that output
/// and enters the one kokeWM moved it to, while it stays minimized.
#[test]
fn a_hidden_window_follows_its_output_across_a_hotplug() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let [_, right] = fixture.output_ids().try_into().expect("two outputs");
    let (mut app, _) = titled(&mut fixture, "foot", "one");
    let id = windows(&fixture)[0];
    place(&mut fixture, id, 1400.0);
    let (mut bar_client, bar) = taskbar(&mut fixture, 3);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    bar_client
        .taskbar_request(bar, 0, TaskbarRequest::SetMinimized)
        .expect("a request");
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    bar_client.clear_taskbar_events(bar);

    fixture.remove_output(right);
    settle(&mut fixture, &mut [&mut app, &mut bar_client]);
    assert_eq!(
        bar_client.taskbar_events(bar),
        [
            TaskbarEvent::OutputLeave(0, "fixture-2".into()),
            TaskbarEvent::OutputEnter(0, "fixture-1".into()),
            TaskbarEvent::Done(0),
        ]
    );
    assert!(minimized(&fixture, id));
}

// --- The rectangles a minimize squeezes into (W4; PR-04; C-04). ---

/// A bar of `height` along the `bottom` or top edge of the output named `output`.
fn bar_spec(output: &str, bottom: bool, height: u32) -> LayerSpec {
    if bottom {
        LayerSpec::bottom_bar(height).on(output)
    } else {
        LayerSpec::top_panel(Layer::Top, height).on(output)
    }
}

/// A taskbar with a bar as `spec` says, mapped.
struct Bar {
    client: TestClient,
    bar: ClientTaskbar,
    surface: ClientLayerSurface,
}

impl Bar {
    fn new(fixture: &mut Fixture, spec: &LayerSpec) -> Self {
        let (mut client, bar) = taskbar(fixture, 3);
        let surface = client.create_layer_surface(spec).expect("a layer surface");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        client.ack_layer_and_attach(surface).expect("mapped");
        settle(fixture, &mut [&mut client]);
        Self {
            client,
            bar,
            surface,
        }
    }

    /// Asks the first toplevel's rectangle to be (x, y, width, height) of the bar.
    fn rectangle(&mut self, x: i32, y: i32, width: i32, height: i32) {
        self.client
            .taskbar_request(
                self.bar,
                0,
                TaskbarRequest::SetRectangle {
                    on: RectangleOn::Layer(self.surface),
                    x,
                    y,
                    width,
                    height,
                },
            )
            .expect("a request");
    }

    fn minimize(&mut self) {
        self.client
            .taskbar_request(self.bar, 0, TaskbarRequest::SetMinimized)
            .expect("a request");
    }
}

/// A fixture whose minimizes squeeze (Wayfire's defaults, the trial passed), with a window
/// of a client.
fn squeezing(fixture: Fixture) -> (Fixture, TestClient, WindowId) {
    let mut fixture = fixture;
    fixture.bypass_trial_markers();
    fixture
        .state_mut()
        .set_transition_defaults(TransitionDefaults::wayfire());
    let (app, _) = titled(&mut fixture, "foot", "one");
    let id = windows(&fixture)[0];
    (fixture, app, id)
}

/// Where the window that squeezes on output `output` (the fixture's only window) squeezes
/// into a moment after its minimize.
fn squeezed_into(fixture: &mut Fixture, output: OutputId) -> Option<Rect<f64, GlobalLogical>> {
    let soon: MonoTime = MonotonicClock
        .now()
        .checked_add(Duration::from_millis(100))
        .expect("a time");
    let scene = fixture.state_mut().scene_at(output, soon);
    scene
        .windows
        .iter()
        .find_map(|w| w.visual.as_ref().and_then(|v| v.squeeze))
        .map(|s| s.into)
}

fn global(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// The squeezimize's own target: the middle of the bottom edge of an output of `width` and
/// `height` at the origin.
fn bottom_middle(width: f64, height: f64) -> Rect<f64, GlobalLogical> {
    global(width / 2.0, height, 0.0, 0.0)
}

/// On the output at scale 1.5, the bar moves from the bottom to the top after it set the
/// rectangle: the window squeezes into the rectangle where the bar is when the minimize
/// starts.
#[test]
fn a_rectangle_is_resolved_when_minimizing_starts_after_the_bar_moved() {
    let (mut fixture, mut app, _) = squeezing(Fixture::two_outputs().expect("a fixture"));
    let [left, _] = fixture.output_ids().try_into().expect("two outputs");
    let mut bar = Bar::new(&mut fixture, &bar_spec("fixture-1", true, 30));
    bar.rectangle(100, 4, 200, 26);
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);

    bar.client.unmap_layer(bar.surface).expect("unmapped");
    bar.client
        .commit_layer_spec(bar.surface, &bar_spec("fixture-1", false, 30))
        .expect("at the top");
    fixture.roundtrip(&mut bar.client).expect("a roundtrip");
    bar.client
        .ack_layer_and_attach(bar.surface)
        .expect("mapped");
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);

    bar.minimize();
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    assert_eq!(
        squeezed_into(&mut fixture, left),
        Some(global(100.0, 4.0, 200.0, 26.0))
    );
}

/// The output moves after the bar set the rectangle: the rectangle moves with it.
#[test]
fn a_rectangle_is_resolved_when_minimizing_starts_after_the_output_moved() {
    let (mut fixture, mut app, _) = squeezing(Fixture::new().expect("a fixture"));
    let output = fixture.output_id();
    let mut bar = Bar::new(&mut fixture, &bar_spec("fixture-1", true, 30));
    bar.rectangle(10, 2, 50, 26);
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    let frame = OutputFrame::new(
        Point::new(0, 200),
        Size::new(1280, 800).expect("a size"),
        Scale120::from_wire(120).expect("a scale"),
        Transform::Normal,
    )
    .expect("a frame");
    fixture.change_output(frame);
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);

    bar.minimize();
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    assert_eq!(
        squeezed_into(&mut fixture, output),
        Some(global(10.0, 200.0 + 770.0 + 2.0, 50.0, 26.0))
    );
}

/// The bar's surface went: the squeezimize's own target.
#[test]
fn a_rectangle_is_resolved_when_minimizing_starts_of_a_gone_surface() {
    let (mut fixture, mut app, _) = squeezing(Fixture::new().expect("a fixture"));
    let output = fixture.output_id();
    let mut bar = Bar::new(&mut fixture, &bar_spec("fixture-1", true, 30));
    bar.rectangle(10, 2, 50, 26);
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    bar.client
        .destroy_layer_surface(bar.surface)
        .expect("destroyed");
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);

    bar.minimize();
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    assert_eq!(
        squeezed_into(&mut fixture, output),
        Some(bottom_middle(1280.0, 800.0))
    );
}

/// Two bars (one on each output) set rectangles, the second one last: a minimize from the
/// first bar squeezes into the first bar's; a minimize from elsewhere into the latest.
#[test]
fn a_rectangle_is_resolved_when_minimizing_starts_of_two_handles() {
    let (mut fixture, mut app, id) = squeezing(Fixture::two_outputs().expect("a fixture"));
    let [left, _] = fixture.output_ids().try_into().expect("two outputs");
    let mut first = Bar::new(&mut fixture, &bar_spec("fixture-1", false, 30));
    let mut second = Bar::new(&mut fixture, &bar_spec("fixture-2", false, 30));
    first.rectangle(10, 0, 40, 30);
    settle(&mut fixture, &mut [&mut app, &mut first.client]);
    second.rectangle(20, 0, 40, 30);
    settle(&mut fixture, &mut [&mut app, &mut second.client]);

    first.minimize();
    settle(
        &mut fixture,
        &mut [&mut app, &mut first.client, &mut second.client],
    );
    assert_eq!(
        squeezed_into(&mut fixture, left),
        Some(global(10.0, 0.0, 40.0, 30.0))
    );

    use crate::app::policy::bridge::Effect;
    use crate::wm::ops::WmOp;
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(id, false)));
    settle(
        &mut fixture,
        &mut [&mut app, &mut first.client, &mut second.client],
    );
    fixture
        .state_mut()
        .apply_effect(Effect::Wm(WmOp::SetMinimized(id, true)));
    settle(
        &mut fixture,
        &mut [&mut app, &mut first.client, &mut second.client],
    );
    assert_eq!(
        squeezed_into(&mut fixture, left),
        Some(global(1280.0 + 20.0, 0.0, 40.0, 30.0)),
        "the latest row, the second bar's"
    );
}

/// Negative coordinates resolve left of and above the surface.
#[test]
fn a_rectangle_is_resolved_when_minimizing_starts_of_negative_coordinates() {
    let (mut fixture, mut app, _) = squeezing(Fixture::new().expect("a fixture"));
    let output = fixture.output_id();
    let mut bar = Bar::new(&mut fixture, &bar_spec("fixture-1", true, 30));
    bar.rectangle(-10, -20, 50, 26);
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    bar.minimize();
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    assert_eq!(
        squeezed_into(&mut fixture, output),
        Some(global(-10.0, 750.0, 50.0, 26.0))
    );
}

/// A rectangle whose far corner overflows `i32`: the squeezimize's own target.
#[test]
fn a_rectangle_is_resolved_when_minimizing_starts_that_overflows() {
    let (mut fixture, mut app, _) = squeezing(Fixture::new().expect("a fixture"));
    let output = fixture.output_id();
    let mut bar = Bar::new(&mut fixture, &bar_spec("fixture-1", true, 30));
    bar.rectangle(i32::MAX - 5, 0, 10, 26);
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    bar.minimize();
    settle(&mut fixture, &mut [&mut app, &mut bar.client]);
    assert_eq!(
        squeezed_into(&mut fixture, output),
        Some(bottom_middle(1280.0, 800.0))
    );
}

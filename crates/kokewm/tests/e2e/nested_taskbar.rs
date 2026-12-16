// SPDX-License-Identifier: GPL-3.0-or-later
//! wlr-foreign-toplevel-management on a nested kokewm (m6-plan W3, W4; 付録 C の C-02,
//! C-03, C-28), driven by a taskbar of waybar's `wlr/taskbar` shape: a bar along the bottom
//! edge (a layer surface), the manager bound at version 3, a button for each toplevel on the
//! bar's output whose rectangle it sets (`set_rectangle`), and its clicks: the left one
//! minimizes the activated window, restores a minimized one and activates any other
//! (`minimize-raise`), the middle one closes. The windows are a test client's, one titled
//! with a marker that kokewm's log must not name.

use std::time::Duration;

use kokewm_core::testkit::client::{
    ClientTaskbar, ClientToplevel, LayerSpec, RectangleOn, ShmContents, TaskbarEvent,
    TaskbarRequest, TaskbarToplevel, TestClient,
};

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::nested_session::{Host, NestedSession};
use crate::sway::HostRenderer;

/// The values of the state array.
const MINIMIZED: u32 = 1;
const ACTIVATED: u32 = 2;

/// A title kokewm's log must not name (m3-plan 3.51).
const MARKER: &str = "kokewm-e2e-title-marker-5d71";

/// How long kokewm may take to tell the bar and the windows what changed.
const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);

/// The bar: its client, its manager and its layer surface along the bottom edge.
struct Bar {
    client: TestClient,
    taskbar: ClientTaskbar,
}

impl Bar {
    /// Binds the manager at version 3 and maps a bar 30 pixels high along the bottom edge.
    fn new(s: &NestedSession) -> (Self, kokewm_core::testkit::client::ClientLayerSurface) {
        let mut client = s.kokewm.connect();
        assert_eq!(
            client.taskbar_global_version(),
            Some(3),
            "the global's version"
        );
        let taskbar = client.bind_taskbar(3).expect("the manager");
        let surface = client
            .create_layer_surface(&LayerSpec::bottom_bar(30))
            .expect("a bar");
        client.roundtrip_blocking().expect("a round trip");
        client
            .ack_layer_and_attach(surface)
            .expect("the bar mapped");
        client.roundtrip_blocking().expect("a round trip");
        (Self { client, taskbar }, surface)
    }

    fn toplevels(&self) -> Vec<TaskbarToplevel> {
        self.client.taskbar_toplevels(self.taskbar)
    }

    fn ask(&mut self, index: usize, request: TaskbarRequest) {
        self.client
            .taskbar_request(self.taskbar, index, request)
            .expect("a request");
        self.client.roundtrip_blocking().expect("a round trip");
    }

    /// Waits until what the bar was told satisfies `ready`.
    fn wait(&mut self, what: &str, ready: impl Fn(&[TaskbarToplevel]) -> bool) {
        let done = poll(TIMEOUT, POLL, || {
            self.client.roundtrip_blocking().expect("a round trip");
            ready(&self.toplevels()).then_some(())
        });
        assert!(done.is_some(), "{what}: {:?}", self.toplevels());
    }
}

/// Maps a window of `app` with `app_id` and `title`.
fn map(app: &mut TestClient, app_id: &str, title: &str) -> ClientToplevel {
    let toplevel = app.create_toplevel().expect("a toplevel");
    app.roundtrip_blocking().expect("a round trip");
    app.set_app_id(toplevel, app_id).expect("an app_id");
    app.set_title(toplevel, title).expect("a title");
    app.ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("mapped");
    app.roundtrip_blocking().expect("a round trip");
    toplevel
}

/// Waits until `app`'s `toplevel` is on an output (`shown`) or on none.
fn wait_shown(app: &mut TestClient, toplevel: ClientToplevel, shown: bool) {
    let done = poll(TIMEOUT, POLL, || {
        app.roundtrip_blocking().expect("a round trip");
        (app.entered_output_names(toplevel).is_empty() != shown).then_some(())
    });
    assert!(done.is_some(), "the window is shown: {}", !shown);
}

/// The index of the toplevel titled `title` the bar was told of.
fn index_of(bar: &Bar, title: &str) -> usize {
    bar.toplevels()
        .iter()
        .position(|t| t.title == title && !t.closed)
        .expect("told of")
}

/// What a left click on a button does (waybar's `minimize-raise`).
fn left_click(bar: &mut Bar, index: usize) {
    let state = bar.toplevels()[index].state.clone();
    let request = if state.contains(&ACTIVATED) {
        TaskbarRequest::SetMinimized
    } else if state.contains(&MINIMIZED) {
        TaskbarRequest::UnsetMinimized
    } else {
        TaskbarRequest::Activate
    };
    bar.ask(index, request);
}

#[test]
fn nested_foreign_toplevel_taskbar() {
    let artifacts = Artifacts::new("nested_foreign_toplevel_taskbar");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);
    let (mut bar, surface) = Bar::new(&s);
    let mut app = s.kokewm.connect();
    let foot = map(&mut app, "foot", MARKER);
    let mpv = map(&mut app, "mpv", "video");
    bar.wait(
        "both windows told, on the bar's output, the newest activated",
        |t| {
            t.len() == 2
                && t.iter().all(|t| t.dones >= 1 && t.outputs.len() == 1)
                && t[1].state == [ACTIVATED]
        },
    );
    let told = bar.toplevels();
    assert_eq!(
        (told[0].app_id.as_str(), told[0].title.as_str()),
        ("foot", MARKER)
    );
    assert_eq!(told[0].outputs, told[1].outputs, "one output");
    for index in 0..2 {
        bar.ask(
            index,
            TaskbarRequest::SetRectangle {
                on: RectangleOn::Layer(surface),
                x: i32::try_from(index).expect("small") * 200,
                y: 2,
                width: 200,
                height: 26,
            },
        );
    }

    // A left click on the activated window minimizes it (into its button); its button
    // stays, on its output.
    let video = index_of(&bar, "video");
    left_click(&mut bar, video);
    bar.wait("minimized, still on its output", |t| {
        t[video].state.contains(&MINIMIZED) && t[video].outputs.len() == 1
    });
    wait_shown(&mut app, mpv, false);
    assert!(
        !bar.client
            .taskbar_events(bar.taskbar)
            .iter()
            .any(|e| matches!(e, TaskbarEvent::OutputLeave(..))),
        "no output_leave"
    );
    // Again: restored and activated, in one click (judgment-log 148).
    left_click(&mut bar, video);
    bar.wait("restored and activated", |t| {
        !t[video].state.contains(&MINIMIZED) && t[video].state.contains(&ACTIVATED)
    });
    wait_shown(&mut app, mpv, true);

    // A left click on another window activates it; a middle click closes it.
    let first = index_of(&bar, MARKER);
    if !bar.toplevels()[first].state.contains(&ACTIVATED) {
        left_click(&mut bar, first);
    }
    bar.wait("activated", |t| t[first].state.contains(&ACTIVATED));
    bar.ask(first, TaskbarRequest::Close);
    let closed = poll(TIMEOUT, POLL, || {
        app.roundtrip_blocking().expect("a round trip");
        app.close_requested(foot).then_some(())
    });
    assert!(closed.is_some(), "the window is asked to close");
    app.unmap(foot).expect("unmapped");
    app.roundtrip_blocking().expect("a round trip");
    bar.wait("closed", |t| t[first].closed);

    let log = s.kokewm.log();
    assert!(!log.contains(MARKER), "a title in kokewm's log");
    drop(app);
    drop(bar);
    s.close_from_host();
}

/// A window its own client minimized stays on the bar, minimized, and the bar restores it
/// (activated: judgment-log 148); minimized again from the bar, an activate restores it too
/// (C-03).
#[test]
fn nested_taskbar_minimized_restore() {
    let artifacts = Artifacts::new("nested_taskbar_minimized_restore");
    let mut s = NestedSession::start(artifacts, Host::full_hd(HostRenderer::Gles2, 1.0), &[]);
    let (mut bar, _) = Bar::new(&s);
    let mut app = s.kokewm.connect();
    let window = map(&mut app, "foot", "one");
    bar.wait("told", |t| t.len() == 1 && t[0].outputs.len() == 1);

    app.set_minimized(window).expect("minimized by its client");
    app.roundtrip_blocking().expect("a round trip");
    bar.wait("minimized, still on its output", |t| {
        t[0].state.contains(&MINIMIZED) && t[0].outputs.len() == 1
    });
    wait_shown(&mut app, window, false);
    bar.ask(0, TaskbarRequest::UnsetMinimized);
    bar.wait("restored and activated", |t| {
        !t[0].state.contains(&MINIMIZED) && t[0].state.contains(&ACTIVATED)
    });
    wait_shown(&mut app, window, true);

    bar.ask(0, TaskbarRequest::SetMinimized);
    bar.wait("minimized from the bar", |t| {
        t[0].state.contains(&MINIMIZED)
    });
    wait_shown(&mut app, window, false);
    bar.ask(0, TaskbarRequest::Activate);
    bar.wait("restored and activated", |t| {
        !t[0].state.contains(&MINIMIZED) && t[0].state.contains(&ACTIVATED)
    });
    wait_shown(&mut app, window, true);
    assert!(
        !bar.client
            .taskbar_events(bar.taskbar)
            .iter()
            .any(|e| matches!(e, TaskbarEvent::OutputLeave(..))),
        "the button never left its output"
    );
    drop(app);
    drop(bar);
    s.close_from_host();
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the applications' sessions with the app: the protocol's requests, errors and events
//! ([`protocol`]), the windows that come back ([`windows`]), and the workspaces they come back
//! to, at login too ([`workspaces`]).

mod protocol;
mod windows;
mod workspaces;

use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use koke_geom::{GlobalLogical, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_time::MonoTime;
use wayland_client::backend::WaylandError;

use crate::app::client::{ClientSandbox, ClientState};
use crate::app::policy::bridge::Effect;
use crate::testkit::client::{
    ClientError, ClientSession, ClientToplevel, ClientToplevelSession, SessionEvent, SessionReason,
    ShmContents, TestClient, ToplevelConfigure,
};
use crate::testkit::fixture::{Fixture, FixtureError};
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// An application with its session.
struct App {
    client: TestClient,
    session: ClientSession,
    /// The id it keeps for its next run.
    id: String,
}

impl App {
    /// An application of the user's that asks for a new session.
    fn new(fixture: &mut Fixture) -> Self {
        let client = fixture.connect().expect("a client");
        Self::asking(fixture, client, SessionReason::Launch, None)
    }

    /// An application of the user's that asks for `id` for `reason`.
    fn again(fixture: &mut Fixture, reason: SessionReason, id: &str) -> Self {
        let client = fixture.connect().expect("a client");
        Self::asking(fixture, client, reason, Some(id))
    }

    fn asking(
        fixture: &mut Fixture,
        mut client: TestClient,
        reason: SessionReason,
        id: Option<&str>,
    ) -> Self {
        let session = client.get_session(reason, id).expect("the global");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let id = match client.session_events(session) {
            [SessionEvent::Created(id)] => id.clone(),
            [SessionEvent::Restored] => id.expect("the id asked for").to_owned(),
            other => panic!("created or restored: {other:?}"),
        };
        Self {
            client,
            session,
            id,
        }
    }

    fn is_restored(&self) -> bool {
        self.client.session_events(self.session) == [SessionEvent::Restored]
    }

    /// Maps a new window named `name`, of the size asked for or else 64x48.
    fn open(&mut self, fixture: &mut Fixture, name: &str) -> Win {
        self.map(fixture, name, false, |_, _| {})
    }

    /// Maps the window named `name` as it was.
    fn reopen(&mut self, fixture: &mut Fixture, name: &str) -> Win {
        self.map(fixture, name, true, |_, _| {})
    }

    /// Maps the window `name`; its client asks for `before` before its first commit.
    fn map(
        &mut self,
        fixture: &mut Fixture,
        name: &str,
        restore: bool,
        before: impl FnOnce(&mut TestClient, ClientToplevel),
    ) -> Win {
        let others = window_ids(fixture);
        let client = &mut self.client;
        let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
        let named = if restore {
            client.restore_in_session(self.session, toplevel, name)
        } else {
            client.add_to_session(self.session, toplevel, name)
        };
        before(client, toplevel);
        client.commit(toplevel).expect("the first commit");
        fixture.roundtrip(client).expect("a roundtrip");
        take_size(client, toplevel);
        fixture.roundtrip(client).expect("a roundtrip");
        let ids = window_ids(fixture);
        let id = ids.into_iter().find(|id| !others.contains(id));
        Win {
            toplevel,
            named: named.expect("a toplevel session"),
            id: id.expect("the window"),
        }
    }

    fn roundtrip(&mut self, fixture: &mut Fixture) {
        fixture.roundtrip(&mut self.client).expect("a roundtrip");
    }

    /// The application ends; returns its session's id.
    fn quit(self, fixture: &mut Fixture) -> String {
        fixture.disconnect(self.client).expect("it goes");
        self.id
    }

    /// What `win`'s client was told first.
    fn first_configure(&self, win: &Win) -> ToplevelConfigure {
        let configures = self.client.configures(win.toplevel);
        configures.first().expect("a configure").1
    }

    /// Whether `win` was told `restored`, once, before its first configure.
    fn is_window_restored(&self, win: &Win) -> bool {
        match self.client.restored_after(win.named) {
            [] => false,
            [0] => true,
            other => panic!("told restored once, before the first configure: {other:?}"),
        }
    }
}

/// A window of an [`App`].
#[derive(Copy, Clone, Debug)]
struct Win {
    toplevel: ClientToplevel,
    named: ClientToplevelSession,
    id: WindowId,
}

/// Acknowledges the latest configure of `toplevel` and commits a buffer of its size.
fn take_size(client: &mut TestClient, toplevel: ClientToplevel) {
    let (serial, configure) = *client.configures(toplevel).last().expect("a configure");
    client.ack_configure(toplevel, serial).expect("acked");
    let contents = match configure.size {
        (0, _) | (_, 0) => ShmContents::Zero,
        (width, height) => ShmContents::SizedPattern { width, height },
    };
    client.attach_shm(toplevel, contents).expect("committed");
}

fn window_ids(fixture: &Fixture) -> Vec<WindowId> {
    let windows = fixture.state().windows();
    windows.iter().map(|(id, _)| id).collect()
}

fn frame_of(fixture: &Fixture, win: &Win) -> Rect<f64, GlobalLogical> {
    fixture.state().windows().rect(win.id).expect("placed")
}

/// Applies `op` as the policy's command would be, and `app` takes the size it asks for.
fn apply(fixture: &mut Fixture, app: &mut App, win: &Win, op: WmOp) {
    let before = app.client.configures(win.toplevel).len();
    fixture.state_mut().apply_effect(Effect::Wm(op));
    app.roundtrip(fixture);
    if app.client.configures(win.toplevel).len() > before {
        take_size(&mut app.client, win.toplevel);
        app.roundtrip(fixture);
    }
}

/// Puts `win` at `frame`.
fn place(fixture: &mut Fixture, app: &mut App, win: &Win, frame: Rect<f64, GlobalLogical>) {
    apply(fixture, app, win, WmOp::Place(win.id, frame));
    assert_eq!(frame_of(fixture, win), frame);
}

/// A kokeWM whose state directory is `state`, as the runtime starts one.
fn started(mut fixture: Fixture, state: &Path) -> Fixture {
    fixture.state_mut().start_session_restore(Some(state));
    fixture
}

/// More time has passed than the applications take to start again, since kokeWM started and
/// since they asked for their sessions.
fn long_after(fixture: &mut Fixture) {
    login_is_over(fixture);
    let restore = &mut fixture.state_mut().session_restore;
    for (_, asked) in restore.asked.values_mut() {
        *asked = MonoTime::from_since_origin(Duration::ZERO);
    }
}

/// More time has passed since kokeWM started than the applications take to start again.
fn login_is_over(fixture: &mut Fixture) {
    let restore = &mut fixture.state_mut().session_restore;
    restore.started = Some(MonoTime::from_since_origin(Duration::ZERO));
}

/// kokeWM ends: its clients go after what is remembered is settled, and its file is written.
fn ended(mut fixture: Fixture, apps: Vec<App>) {
    fixture.state_mut().end_session_restore();
    for app in apps {
        app.quit(&mut fixture);
    }
}

/// The frame of the fixture's second output.
fn right_of_the_first() -> OutputFrame {
    OutputFrame::new(
        Point::new(1280, 0),
        Size::new(1280, 800).expect("a size"),
        Scale120::from_wire(120).expect("a scale"),
        Transform::Normal,
    )
    .expect("a frame")
}

fn state_dir() -> tempfile::TempDir {
    tempfile::tempdir().expect("a directory for the test")
}

/// A client whose data is made by `data` from the plain one.
fn connect_as(fixture: &mut Fixture, data: impl FnOnce(ClientState) -> ClientState) -> TestClient {
    let (ours, theirs) = UnixStream::pair().expect("a socket pair");
    let state = fixture.state_mut();
    let plain = ClientState::new(state.census()).expect("a client's data");
    state
        .insert_client_data(ours, data(plain))
        .expect("a client");
    let mut client = TestClient::new(theirs).expect("a client");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
}

/// A client of the sandboxed application `app_id` (`None`: its sandbox does not say).
fn connect_sandboxed(fixture: &mut Fixture, app_id: Option<&str>) -> TestClient {
    connect_as(fixture, |data| {
        data.sandboxed(ClientSandbox {
            engine: Some("org.flatpak".into()),
            app_id: app_id.map(str::to_owned),
            instance_id: Some("1".into()),
        })
    })
}

/// The interface and the code of the protocol error the roundtrip `result` ended with.
fn error_of(result: Result<(), FixtureError>) -> (String, u32) {
    match result {
        Err(FixtureError::Client(ClientError::Wayland(WaylandError::Protocol(e)))) => {
            (e.object_interface, e.code)
        }
        other => panic!("not a protocol error: {other:?}"),
    }
}

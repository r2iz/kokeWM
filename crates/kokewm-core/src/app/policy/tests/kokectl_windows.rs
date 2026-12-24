// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: what kokectl asks of a window's states, place and workspace, and the session's exit
//! (ADR-020 decisions 13 to 16), as requests answered by the app, with a policy host and
//! without one (FloatingPolicy): the window's selector, the states as a taskbar's, the moves
//! and resizes with their refusals and limits, the sends on an output and to another, what the
//! policy is told, and the lock.

use koke_geom::{GlobalLogical, Rect};
use koke_ipc::{
    ErrorCode, Request as Ask, Response, StateChange, Value, WindowSelector, WindowState as State_,
    reply,
};
use koke_policy::contract::{
    ChangeReason, Command, DecorationMode, Event, FractionRect, FullscreenAction,
    GroupId as PolicyGroupId, ManageReply, PolicyOutputId, Reply, RequestKind, Size, SnapEdge,
    SnapResult, SnapTrigger, SnapZone, SnapZoneId, TiledEdges, ToPolicy, ToplevelAction,
    WindowState,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity;

use super::Hosted;
use super::kokectl::{code, groups, requests};
use crate::app::State;
use crate::app::deferred::AppData;
use crate::app::ipc::{IpcTarget, answer};
use crate::app::output_change::{OutputChange, OutputChangeError, PowerChange};
use crate::app::policy::bridge::policy_window;
use crate::app::policy::remote::RemoteLimits;
use crate::app::services::RestartError;
use crate::app::supervisor::{ServiceId, SupervisorError};
use crate::testkit::client::{ClientToplevel, LayerSpec, ShmContents, TestClient};
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTMETA};
use crate::wm::WindowId;
use crate::wm::groups::GroupId;
use crate::wm::ops::WindowMode;

/// What a request refuses or bounds: outputs that are off, sizes too small or too large.
mod bounds;
/// Windows sent to another output whose clients take their size there late.
mod late;
/// The windows on their way: a request while a client has not taken its size yet.
mod pending;

/// A backend that counts the exits asked of it, if it can end the session.
struct Target<'a> {
    state: &'a mut State,
    exits: Option<u32>,
}

impl AppData for Target<'_> {
    fn state_mut(&mut self) -> &mut State {
        self.state
    }
}

impl IpcTarget for Target<'_> {
    fn change_output(&mut self, _: &OutputChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    fn power_outputs(&mut self, _: &PowerChange) -> Result<(), OutputChangeError> {
        Err(OutputChangeError::Unsupported)
    }

    fn restart_service(&mut self, svc: ServiceId) -> Result<(), RestartError> {
        Err(SupervisorError::Unknown(svc).into())
    }

    fn end_session(&mut self) -> bool {
        self.exits.as_mut().map(|exits| *exits += 1).is_some()
    }
}

/// The app's answer to `request`.
fn ask(fixture: &mut Fixture, request: Ask) -> Response {
    let mut target = Target {
        state: fixture.state_mut(),
        exits: None,
    };
    answer(&mut target, request)
}

/// `toplevel list`.
fn listed(fixture: &mut Fixture) -> Vec<reply::ListedToplevel> {
    match ask(fixture, Ask::ToplevelList) {
        Response::Ok(value) => {
            reply::decode::<reply::ToplevelList>(value)
                .expect("a list")
                .toplevels
        }
        refused => panic!("{refused:?}"),
    }
}

const DONE: Response = Response::Ok(Value::Null);

fn to(id: &WindowSelector, x: f64, y: f64, output: Option<&str>) -> Ask {
    Ask::ToplevelMove {
        id: id.clone(),
        x,
        y,
        output: output.map(Into::into),
    }
}

fn sized(id: &WindowSelector, width: f64, height: f64) -> Ask {
    Ask::ToplevelResize {
        id: id.clone(),
        width,
        height,
    }
}

fn send(id: &WindowSelector, workspace: Option<u32>, output: Option<&str>) -> Ask {
    Ask::ToplevelSend {
        id: id.clone(),
        workspace,
        output: output.map(Into::into),
    }
}

fn state_of(id: &WindowSelector, state: State_, to: StateChange) -> Ask {
    Ask::ToplevelState {
        id: id.clone(),
        state,
        to,
    }
}

/// A frame: its left, its top, its width and its height.
type Place = (f64, f64, f64, f64);

/// A window of a [`Desk`].
struct Win {
    id: WindowId,
    toplevel: ClientToplevel,
    /// Its identifier, as `toplevel list` gives it.
    name: WindowSelector,
}

/// Two outputs side by side (each 1280x800 logical) and a host that placed the windows of a
/// client: fixture-1 shows group 11 (12 is its other one), fixture-2 group 21, and any output
/// may show 30.
struct Desk {
    hosted: Hosted,
    client: TestClient,
    windows: Vec<Win>,
}

impl Desk {
    /// Windows at `rects` (x, y, width, height), each in its group; the last has the focus.
    fn new(rects: &[(Place, u32)]) -> Self {
        Self::on(Fixture::two_outputs().expect("a fixture"), rects)
    }

    /// [`Self::new`] on the two outputs of `fixture`.
    fn on(fixture: Fixture, rects: &[(Place, u32)]) -> Self {
        let mut hosted = Hosted::speaking(fixture, RemoteLimits::default(), 5);
        let client = hosted.fixture.connect().expect("a client");
        let outputs = hosted.fixture.output_ids();
        let mut commands = vec![Command::ResetDeclarations, Command::DeclareGroups(groups())];
        for (output, group) in outputs.iter().zip([11, 21]) {
            commands.push(Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: PolicyGroupId(group),
                transition: None,
            });
        }
        hosted.send(commands);
        let mut desk = Self {
            hosted,
            client,
            windows: Vec::new(),
        };
        for &(rect, group) in rects {
            desk.map(rect, group, None);
        }
        let _ = desk.told();
        desk
    }

    /// Maps a window (a dialog of window `parent`) the host places at `rect` in `group`.
    fn map(&mut self, rect: Place, group: u32, parent: Option<usize>) {
        self.map_in(WindowState::Normal, rect, group, parent);
    }

    /// [`Self::map`], the window in `state` from the start.
    fn map_in(&mut self, state: WindowState, rect: Place, group: u32, parent: Option<usize>) {
        let toplevel = (self.client.create_toplevel_without_commit()).expect("a toplevel");
        if let Some(parent) = parent {
            let parent = self.windows[parent].toplevel;
            self.client.set_parent(toplevel, parent).expect("a request");
        }
        self.client.commit(toplevel).expect("the initial commit");
        self.roundtrip();
        let request = self.hosted.request();
        assert!(matches!(request.kind, RequestKind::Manage { .. }));
        let (x, y, width, height) = rect;
        self.hosted.answer(
            &request,
            Reply::Manage(ManageReply {
                x,
                y,
                size: Some(Size { width, height }),
                state,
                focus: true,
                decoration: DecorationMode::Client,
                open: None,
                group: Some(PolicyGroupId(group)),
                tiled: TiledEdges::NONE,
            }),
        );
        self.roundtrip();
        self.commit(toplevel);
        let names: Vec<_> = listed(&mut self.hosted.fixture)
            .into_iter()
            .map(|t| t.info.id)
            .collect();
        let list = self.hosted.fixture.state().toplevel_list();
        let (name, id) = (list.list().iter())
            .map(|t| (list.identifier(t.id), list.window(t.id).expect("mapped")))
            .find(|(_, id)| self.windows.iter().all(|w| w.id != *id))
            .expect("a new window");
        assert!(names.contains(&name));
        self.windows.push(Win {
            id,
            toplevel,
            name: name.into(),
        });
    }

    fn roundtrip(&mut self) {
        let client = &mut self.client;
        self.hosted.fixture.roundtrip(client).expect("a roundtrip");
    }

    /// The client takes the size `toplevel` was configured with last.
    fn commit(&mut self, toplevel: ClientToplevel) {
        self.roundtrip();
        let size = (self.client.last_configure(toplevel))
            .expect("a configure")
            .size;
        self.draw(toplevel, size);
    }

    /// The client answers `toplevel`'s last configure with a window of `width` by `height`.
    fn draw(&mut self, toplevel: ClientToplevel, (width, height): (i32, i32)) {
        let contents = ShmContents::Sparse {
            width,
            height,
            stride: width * 4,
        };
        self.client
            .ack_configure_and_attach_shm(toplevel, contents)
            .expect("attached");
        self.roundtrip();
    }

    fn name(&self, at: usize) -> WindowSelector {
        self.windows[at].name.clone()
    }

    fn ask(&mut self, request: Ask) -> Response {
        ask(&mut self.hosted.fixture, request)
    }

    /// Window `at`'s client takes the size it was asked for.
    fn takes(&mut self, at: usize) {
        self.commit(self.windows[at].toplevel);
    }

    /// The host sets window `at`'s state; its client has not taken the size.
    fn ask_state(&mut self, at: usize, state: WindowState) {
        let id = policy_window(self.windows[at].id);
        self.hosted.send(vec![Command::SetState {
            id,
            state,
            transition: None,
        }]);
    }

    /// The host sets window `at`'s state, and its client takes the size.
    fn set_state(&mut self, at: usize, state: WindowState) {
        self.ask_state(at, state);
        self.takes(at);
        let _ = self.told();
    }

    /// The user drops window `at`, held at (`x`, `y`), at the left edge of fixture-1, which
    /// snaps it to that output's left half, and its client takes the size.
    fn snap_left(&mut self, at: usize, x: f64, y: f64) {
        self.drop_left(at, x, y);
        self.takes(at);
        assert_eq!(self.rect(at), (0.0, 0.0, 640.0, 800.0));
        let _ = self.told();
    }

    /// [`Self::snap_left`] before the client took the size.
    fn drop_left(&mut self, at: usize, x: f64, y: f64) {
        self.drop_at(at, (x, y), (SnapEdge::Left, 0.0));
    }

    /// The user drops window `at`, held at `held`, at the left or right `edge` of an output,
    /// which is at `x`: it snaps to that half of the output. Its client has not taken the size.
    fn drop_at(&mut self, at: usize, held: (f64, f64), (edge, x): (SnapEdge, f64)) {
        let half = if edge == SnapEdge::Left { 0.0 } else { 0.5 };
        (self.hosted).send(vec![Command::DeclareSnapZones(vec![SnapZone {
            id: SnapZoneId(1),
            outputs: Vec::new(),
            trigger: SnapTrigger {
                edge,
                depth: 10.0,
                corner: 100.0,
                inner_edges: true,
            },
            result: SnapResult::Rect(FractionRect {
                x: half,
                y: 0.0,
                width: 0.5,
                height: 1.0,
            }),
            transition: None,
        }])]);
        let fixture = &mut self.hosted.fixture;
        fixture.pointer_at(held.0, held.1);
        fixture.key(KEY_LEFTMETA, true);
        fixture.button(BTN_LEFT, true);
        fixture.pointer_at(x, 300.0);
        fixture.button(BTN_LEFT, false);
        fixture.key(KEY_LEFTMETA, false);
        assert!(self.snapped(at));
    }

    fn snapped(&self, at: usize) -> bool {
        (self.hosted.fixture.state().windows()).is_snapped(self.windows[at].id)
    }

    fn rect(&self, at: usize) -> Place {
        rect(&self.hosted.fixture, self.windows[at].id)
    }

    fn group(&self, at: usize) -> Option<u32> {
        let windows = self.hosted.fixture.state().windows();
        windows.group(self.windows[at].id).map(|GroupId(id)| id)
    }

    fn shown(&self, at: usize) -> bool {
        (self.hosted.fixture.state().windows()).is_shown(self.windows[at].id)
    }

    /// The window with the focus.
    fn focus(&self) -> Option<usize> {
        let focus = self.hosted.fixture.state().window_focus()?;
        self.windows.iter().position(|w| w.id == focus)
    }

    /// The windows the host was told changed since, with why.
    fn told(&mut self) -> Vec<(usize, ChangeReason)> {
        (self.hosted.host.pending().into_iter())
            .filter_map(|msg| match msg {
                ToPolicy::Event(Event::WindowChanged { info, reason, .. }) => {
                    let at = (self.windows.iter()).position(|w| policy_window(w.id) == info.id)?;
                    Some((at, reason))
                }
                _ => None,
            })
            .collect()
    }

    /// The windows the host was told the user changed since.
    fn told_interactive(&mut self) -> Vec<usize> {
        (self.told().into_iter())
            .filter(|(_, reason)| *reason == ChangeReason::Interactive)
            .map(|(at, _)| at)
            .collect()
    }
}

fn rect(fixture: &Fixture, id: WindowId) -> Place {
    let rect: Rect<f64, GlobalLogical> = fixture.state().windows().rect(id).expect("placed");
    (rect.left(), rect.top(), rect.width(), rect.height())
}

/// Locks the session of `fixture`, every output showing the lock.
fn lock(fixture: &mut Fixture) -> TestClient {
    let mut locker = fixture.connect().expect("a lock client");
    locker.lock_session().expect("a lock");
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    for id in fixture.output_ids() {
        assert!(fixture.state_mut().scene_lock(id).is_some());
        fixture.state_mut().lock_frame_shown(id);
    }
    fixture.roundtrip(&mut locker).expect("a roundtrip");
    assert!(locker.is_locked());
    locker
}

#[test]
fn the_list_tells_where_the_windows_are_and_a_move_takes_it_back() {
    let mut desk = Desk::new(&[
        ((100.0, 50.0, 400.0, 300.0), 11),
        ((1380.0, 60.0, 320.0, 240.0), 21),
    ]);
    let list = listed(&mut desk.hosted.fixture);
    let place = |t: &reply::ListedToplevel| {
        let g = t.geometry.expect("placed");
        (g.x, g.y, g.width, g.height)
    };
    assert_eq!(place(&list[0]), (100.0, 50.0, 400.0, 300.0));
    assert_eq!(place(&list[1]), (1380.0, 60.0, 320.0, 240.0));
    assert_eq!([list[0].workspace, list[1].workspace], [Some(11), Some(21)]);
    assert_eq!(list[1].info.output.as_deref(), Some("fixture-2"));

    assert_eq!(desk.ask(to(&desk.name(0), -40.0, 7.5, None)), DONE);
    assert_eq!(desk.rect(0), (-40.0, 7.5, 400.0, 300.0), "past the edge");
    let list = listed(&mut desk.hosted.fixture);
    assert_eq!(place(&list[0]), (-40.0, 7.5, 400.0, 300.0));
    assert_eq!(desk.told_interactive(), [0]);
    assert_eq!(desk.focus(), Some(1), "a move gives no focus");

    // Where it is: nobody is told.
    assert_eq!(desk.ask(to(&desk.name(0), -40.0, 7.5, None)), DONE);
    assert!(desk.told_interactive().is_empty());
    // Enough of it stays on an output, as for the policy's places.
    assert_eq!(desk.ask(to(&desk.name(0), -9000.0, 20.0, None)), DONE);
    assert_eq!(desk.rect(0).0, 32.0 - 400.0);
}

#[test]
fn a_window_moved_onto_another_output_joins_the_workspace_it_shows() {
    let mut desk = Desk::new(&[
        ((100.0, 50.0, 400.0, 300.0), 11),
        ((0.0, 0.0, 100.0, 100.0), 11),
    ]);
    assert_eq!(
        desk.ask(to(&desk.name(0), 20.0, 30.0, Some("fixture-2"))),
        DONE
    );
    assert_eq!(desk.rect(0), (1300.0, 30.0, 400.0, 300.0));
    assert_eq!(desk.group(0), Some(21));
    assert!(desk.shown(0));
    assert_eq!(desk.told_interactive(), [0]);

    let unknown = desk.ask(to(&desk.name(0), 0.0, 0.0, Some("DP-9")));
    assert_eq!(code(unknown), Some(ErrorCode::NotFound));

    // The policy has the last word: it places the window it was told of.
    let id = policy_window(desk.windows[0].id);
    desk.hosted.send(vec![Command::Place {
        id,
        rect: koke_policy::contract::Rect {
            x: 1400.0,
            y: 90.0,
            width: 400.0,
            height: 300.0,
        },
        transition: None,
    }]);
    assert_eq!(desk.rect(0), (1400.0, 90.0, 400.0, 300.0));
}

#[test]
fn a_resize_keeps_the_corner_and_the_clients_limits() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    let toplevel = desk.windows[0].toplevel;
    desk.client.set_min_size(toplevel, 200, 150).expect("asked");
    desk.client.set_max_size(toplevel, 900, 0).expect("asked");
    desk.client.commit(toplevel).expect("committed");
    desk.roundtrip();

    assert_eq!(desk.ask(sized(&desk.name(0), 640.0, 480.0)), DONE);
    assert_eq!(desk.rect(0).2, 400.0, "its client has not taken it");
    assert!(desk.told_interactive().is_empty(), "nor is the policy told");
    // A move meanwhile keeps the size asked for.
    assert_eq!(desk.ask(to(&desk.name(0), 10.0, 20.0, None)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (10.0, 20.0, 640.0, 480.0));
    assert_eq!(desk.told_interactive(), [0], "once");

    assert_eq!(desk.ask(sized(&desk.name(0), 20.0, 20.0)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (10.0, 20.0, 200.0, 150.0), "its least");
    assert_eq!(desk.ask(sized(&desk.name(0), 5000.0, 700.0)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (10.0, 20.0, 900.0, 700.0), "its most");
    let empty = desk.ask(sized(&desk.name(0), 0.0, 700.0));
    assert_eq!(code(empty), Some(ErrorCode::BadRequest));
}

#[test]
fn a_resize_onto_another_output_keeps_the_window_in_sight() {
    let mut desk = Desk::new(&[((1000.0, 50.0, 200.0, 300.0), 11)]);
    assert_eq!(desk.ask(sized(&desk.name(0), 900.0, 300.0)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (1000.0, 50.0, 900.0, 300.0));
    assert_eq!(desk.group(0), Some(21), "most of it is there now");
    assert!(desk.shown(0));
    assert_eq!(desk.focus(), Some(0));
}

#[test]
fn a_maximized_or_fullscreen_window_is_not_moved_nor_resized() {
    for (state, names) in [
        (WindowState::Maximized, "maximize"),
        (WindowState::Fullscreen, "fullscreen"),
    ] {
        let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
        desk.set_state(0, state);
        let before = desk.rect(0);
        for request in [
            to(&desk.name(0), 0.0, 0.0, None),
            sized(&desk.name(0), 500.0, 500.0),
        ] {
            let Response::Error { code, message } = desk.ask(request) else {
                panic!("refused");
            };
            assert_eq!(code, ErrorCode::Refused);
            assert!(message.contains(names), "{message}");
        }
        assert_eq!(desk.rect(0), before);
        assert!(desk.told_interactive().is_empty());
    }
}

#[test]
fn a_snapped_window_leaves_its_snap_when_it_is_moved() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    desk.snap_left(0, 300.0, 100.0);
    assert_eq!(desk.ask(to(&desk.name(0), 50.0, 60.0, None)), DONE);
    desk.takes(0);
    assert_eq!(desk.rect(0), (50.0, 60.0, 640.0, 800.0));
    assert!(!desk.snapped(0));
}

#[test]
fn a_snapped_window_sent_to_another_output_goes_at_its_own_size() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    desk.snap_left(0, 300.0, 100.0);
    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
    assert!(desk.shown(0), "while its client has not taken the size");
    desk.takes(0);
    assert_eq!(desk.rect(0), (1280.0, 0.0, 400.0, 300.0));
    assert_eq!((desk.group(0), desk.shown(0)), (Some(21), true));
    assert!(!desk.snapped(0));
}

/// The output a window is on is the one it overlaps most, whichever the taskbars name.
#[test]
fn a_window_across_two_outputs_is_sent_from_the_one_it_is_on() {
    let straddling = || {
        let mut desk = Desk::new(&[((700.0, 50.0, 400.0, 300.0), 11)]);
        assert_eq!(desk.ask(to(&desk.name(0), 1090.0, 50.0, None)), DONE);
        assert_eq!((desk.group(0), desk.shown(0)), (Some(21), true));
        let _ = desk.told();
        desk
    };
    let mut desk = straddling();
    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
    assert_eq!(desk.rect(0), (1090.0, 50.0, 400.0, 300.0), "it is there");
    assert!(desk.told_interactive().is_empty());

    assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-1"))), DONE);
    assert_eq!(desk.rect(0), (0.0, 50.0, 400.0, 300.0), "wholly");
    assert_eq!((desk.group(0), desk.shown(0)), (Some(11), true));
    assert_eq!(desk.focus(), Some(0));

    let mut desk = straddling();
    assert_eq!(desk.ask(send(&desk.name(0), Some(12), None)), DONE);
    assert_eq!(desk.rect(0), (0.0, 50.0, 400.0, 300.0));
    assert_eq!((desk.group(0), desk.shown(0)), (Some(12), false));
    assert_eq!(desk.focus(), None, "it is out of sight");
}

#[test]
fn a_window_the_user_drags_is_left_to_them() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    let fixture = &mut desk.hosted.fixture;
    fixture.pointer_at(300.0, 100.0);
    fixture.key(KEY_LEFTMETA, true);
    fixture.button(BTN_LEFT, true);
    fixture.pointer_at(310.0, 110.0);
    for request in [
        to(&desk.name(0), 0.0, 0.0, None),
        sized(&desk.name(0), 500.0, 500.0),
        send(&desk.name(0), Some(12), None),
    ] {
        assert_eq!(code(desk.ask(request)), Some(ErrorCode::Refused));
    }
    let fixture = &mut desk.hosted.fixture;
    fixture.button(BTN_LEFT, false);
    fixture.key(KEY_LEFTMETA, false);
    assert_eq!(desk.rect(0), (110.0, 60.0, 400.0, 300.0));
    assert_eq!(desk.ask(to(&desk.name(0), 0.0, 0.0, None)), DONE);
}

#[test]
fn focused_names_the_window_managers_focus() {
    let mut desk = Desk::new(&[
        ((100.0, 50.0, 400.0, 300.0), 11),
        ((600.0, 50.0, 400.0, 300.0), 11),
    ]);
    // A launcher takes the keyboard; the window keeps the focus.
    let layer = desk
        .client
        .create_layer_surface(&LayerSpec::centered(
            Layer::Overlay,
            (200, 200),
            KeyboardInteractivity::Exclusive,
        ))
        .expect("a layer surface");
    desk.roundtrip();
    desk.client.ack_layer_and_attach(layer).expect("attached");
    desk.roundtrip();
    assert_eq!(desk.focus(), Some(1));
    let focused = WindowSelector::Focused;
    assert_eq!(desk.ask(to(&focused, 5.0, 6.0, None)), DONE);
    assert_eq!(desk.rect(1), (5.0, 6.0, 400.0, 300.0));
    let Response::Ok(value) = desk.ask(Ask::DebugUi {
        window: Some(focused.clone()),
        text_page: None,
    }) else {
        panic!("answered");
    };
    let ui = reply::decode::<reply::Ui>(value).expect("the ui");
    assert_eq!(
        WindowSelector::from(ui.windows[0].id.as_str()),
        desk.name(1)
    );

    // None has the focus.
    let mut empty = Desk::new(&[]);
    for request in [
        Ask::ToplevelActivate {
            id: focused.clone(),
        },
        Ask::ToplevelClose {
            id: focused.clone(),
        },
        state_of(&focused, State_::Maximized, StateChange::Toggle),
        to(&focused, 0.0, 0.0, None),
        send(&focused, Some(11), None),
        Ask::DebugUi {
            window: Some(focused.clone()),
            text_page: None,
        },
    ] {
        let Response::Error { code, message } = empty.ask(request) else {
            panic!("none has the focus");
        };
        assert_eq!(code, ErrorCode::NotFound);
        assert_eq!(message, "no window has the focus");
    }
}

#[test]
fn the_states_are_asked_of_the_policy_as_a_taskbars_are() {
    let mut desk = Desk::new(&[((100.0, 50.0, 400.0, 300.0), 11)]);
    let id = desk.windows[0].id;
    for (state, action) in [
        (State_::Maximized, ToplevelAction::SetMaximized(true)),
        (State_::Minimized, ToplevelAction::SetMinimized(true)),
        (
            State_::Fullscreen,
            ToplevelAction::SetFullscreen(FullscreenAction {
                fullscreen: true,
                output: None,
            }),
        ),
    ] {
        // Off it is already: nothing is asked.
        let off = state_of(&desk.name(0), state, StateChange::Off);
        assert_eq!(desk.ask(off), DONE);
        assert!(requests(&mut desk.hosted).is_empty());
        for to in [StateChange::On, StateChange::Toggle] {
            assert_eq!(desk.ask(state_of(&desk.name(0), state, to)), DONE);
            let request = desk.hosted.request();
            assert!(
                matches!(&request.kind, RequestKind::Toplevel(t)
                    if t.action == action && t.id == policy_window(id)),
                "{:?}",
                request.kind
            );
            desk.hosted.answer(&request, Reply::Allow(false));
        }
    }
    let windows = desk.hosted.fixture.state().windows();
    assert_eq!(windows.mode(id), Some(WindowMode::Normal), "refused");

    let toggle = |desk: &mut Desk| {
        let toggle = state_of(&desk.name(0), State_::Maximized, StateChange::Toggle);
        assert_eq!(desk.ask(toggle), DONE);
        let request = desk.hosted.request();
        desk.hosted.answer(&request, Reply::Allow(true));
        desk.takes(0);
        desk.hosted.fixture.state().windows().mode(id)
    };
    assert_eq!(toggle(&mut desk), Some(WindowMode::Maximized));
    assert_eq!(desk.rect(0), (0.0, 0.0, 1280.0, 800.0));
    assert_eq!(toggle(&mut desk), Some(WindowMode::Normal));
    // Out of it, it can be moved.
    assert_eq!(desk.ask(to(&desk.name(0), 9.0, 9.0, None)), DONE);
    assert_eq!(desk.rect(0), (9.0, 9.0, 400.0, 300.0));
}

#[test]
fn a_send_on_its_output_is_the_expos() {
    let mut desk = Desk::new(&[
        ((100.0, 50.0, 400.0, 300.0), 11),
        ((600.0, 50.0, 400.0, 300.0), 11),
    ]);
    desk.map((620.0, 80.0, 100.0, 80.0), 11, Some(1));
    let _ = desk.told();
    assert_eq!(desk.focus(), Some(2));

    assert_eq!(desk.ask(send(&desk.name(1), Some(12), None)), DONE);
    assert_eq!(
        [desk.group(1), desk.group(2)],
        [Some(12); 2],
        "its dialog too"
    );
    assert_eq!(desk.rect(1), (600.0, 50.0, 400.0, 300.0));
    assert_eq!(desk.rect(2), (620.0, 80.0, 100.0, 80.0));
    assert!(!desk.shown(1) && !desk.shown(2));
    assert_eq!(desk.focus(), Some(0), "the front one left there");
    let output = desk.hosted.fixture.output_ids()[0];
    let windows = desk.hosted.fixture.state().windows();
    assert_eq!(windows.shown_group(output), Some(GroupId(11)), "it stays");
    let mut told = desk.told_interactive();
    told.sort_unstable();
    assert_eq!(told, [1, 2]);

    // In it already: nobody is told.
    assert_eq!(desk.ask(send(&desk.name(1), Some(12), None)), DONE);
    assert!(desk.told_interactive().is_empty());
    // By its output alone it comes back to the workspace shown there; into one any output may
    // show, it goes on its own.
    let back = send(&desk.name(1), None, Some("fixture-1"));
    assert_eq!(desk.ask(back), DONE);
    assert_eq!([desk.group(1), desk.group(2)], [Some(11); 2]);
    assert!(desk.shown(1));
    assert_eq!(desk.ask(send(&desk.name(0), Some(30), None)), DONE);
    assert_eq!(desk.group(0), Some(30));
    assert_eq!(desk.rect(0), (100.0, 50.0, 400.0, 300.0));
}

#[test]
fn a_send_to_another_output_keeps_the_offset_and_the_family() {
    let mut desk = Desk::new(&[
        ((0.0, 0.0, 100.0, 100.0), 11),
        ((600.0, 50.0, 400.0, 300.0), 11),
    ]);
    desk.map((620.0, 80.0, 100.0, 80.0), 11, Some(1));
    let _ = desk.told();

    // By its workspace alone, which fixture-2 shows.
    assert_eq!(desk.ask(send(&desk.name(1), Some(21), None)), DONE);
    assert_eq!(desk.rect(1), (1880.0, 50.0, 400.0, 300.0));
    assert_eq!(desk.rect(2), (1900.0, 80.0, 100.0, 80.0));
    assert_eq!([desk.group(1), desk.group(2)], [Some(21); 2]);
    assert!(desk.shown(1) && desk.shown(2));
    assert_eq!(desk.focus(), Some(2), "it is in sight");
    let mut told = desk.told_interactive();
    told.sort_unstable();
    assert_eq!(told, [1, 2]);

    // Into a workspace that is not shown there: the focus stays behind.
    assert_eq!(desk.ask(send(&desk.name(2), Some(12), None)), DONE);
    assert_eq!(desk.rect(1), (600.0, 50.0, 400.0, 300.0));
    assert!(!desk.shown(1) && !desk.shown(2));
    assert_eq!(desk.focus(), Some(0));
}

#[test]
fn a_maximized_or_fullscreen_window_sent_to_another_output_fills_it() {
    for (state, mode) in [
        (WindowState::Maximized, WindowMode::Maximized),
        (WindowState::Fullscreen, WindowMode::Fullscreen),
    ] {
        let mut desk = Desk::new(&[((600.0, 50.0, 400.0, 300.0), 11)]);
        desk.set_state(0, state);
        assert_eq!(desk.rect(0), (0.0, 0.0, 1280.0, 800.0));
        // As large as the one it leaves: there is no size to wait for (`pending` has others).
        assert_eq!(desk.ask(send(&desk.name(0), None, Some("fixture-2"))), DONE);
        assert_eq!(desk.rect(0), (1280.0, 0.0, 1280.0, 800.0), "{state:?}");
        assert_eq!(desk.group(0), Some(21));
        assert!(desk.shown(0));
        assert_eq!(desk.focus(), Some(0));
        assert_eq!(desk.told_interactive(), [0]);
        let id = desk.windows[0].id;
        assert_eq!(
            desk.hosted.fixture.state().windows().mode(id),
            Some(mode),
            "it stays so"
        );

        // Back at its own size, it is on that output.
        desk.set_state(0, WindowState::Normal);
        assert_eq!(desk.rect(0), (1880.0, 50.0, 400.0, 300.0), "{state:?}");
        assert!(desk.shown(0));
    }
}

#[test]
fn a_send_nowhere_is_refused_and_changes_nothing() {
    let mut desk = Desk::new(&[((600.0, 50.0, 400.0, 300.0), 11)]);
    let name = desk.name(0);
    for (request, why) in [
        (send(&name, Some(99), None), ErrorCode::NotFound),
        (send(&name, None, Some("DP-9")), ErrorCode::NotFound),
        (send(&name, None, None), ErrorCode::BadRequest),
        (send(&name, Some(21), Some("fixture-1")), ErrorCode::Refused),
        (
            send(&"nobody.0".into(), Some(12), None),
            ErrorCode::NotFound,
        ),
    ] {
        assert_eq!(code(desk.ask(request.clone())), Some(why), "{request:?}");
    }
    assert_eq!(desk.rect(0), (600.0, 50.0, 400.0, 300.0));
    assert_eq!(desk.group(0), Some(11));
    assert!(desk.told_interactive().is_empty());

    // The monitor of 21 goes: its workspaces are nowhere.
    let gone = desk.hosted.fixture.output_ids()[1];
    desk.hosted.fixture.remove_output(gone);
    let away = desk.ask(send(&name, Some(21), None));
    assert_eq!(code(away), Some(ErrorCode::Refused));
    assert_eq!(desk.group(0), Some(11));
}

#[test]
fn a_locked_session_keeps_its_windows_where_they_are() {
    let mut desk = Desk::new(&[
        ((600.0, 50.0, 400.0, 300.0), 11),
        ((100.0, 50.0, 400.0, 300.0), 11),
    ]);
    let mut locker = lock(&mut desk.hosted.fixture);
    let _ = desk.told();
    for request in [
        to(&desk.name(0), 0.0, 0.0, None),
        sized(&desk.name(0), 500.0, 500.0),
        send(&desk.name(0), Some(12), None),
        Ask::SessionExit,
    ] {
        let Response::Error { code, message } = desk.ask(request) else {
            panic!("refused");
        };
        assert_eq!(code, ErrorCode::Refused);
        assert_eq!(message, "the session is locked");
    }
    assert!(desk.told_interactive().is_empty());
    // The states are a taskbar's: asked while locked.
    let minimize = state_of(&desk.name(0), State_::Minimized, StateChange::On);
    assert_eq!(desk.ask(minimize), DONE);
    let request = desk.hosted.request();
    assert!(matches!(&request.kind, RequestKind::Toplevel(t)
        if t.action == ToplevelAction::SetMinimized(true)));
    desk.hosted.answer(&request, Reply::Allow(true));
    locker.unlock_session().expect("an unlock");
    desk.hosted
        .fixture
        .roundtrip(&mut locker)
        .expect("a roundtrip");
    assert_eq!(desk.ask(to(&desk.name(0), 0.0, 0.0, None)), DONE);
    assert_eq!(desk.rect(0).0, 0.0, "minimized, it moves all the same");
}

/// With no policy host (FloatingPolicy decides, no workspaces), the same requests work.
#[test]
fn it_all_works_with_no_policy_host() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture.map_toplevel(&mut client).expect("mapped");
    let id = fixture.state().windows().world().stack[0];
    let focused = WindowSelector::Focused;
    let maximize = |to| state_of(&focused, State_::Maximized, to);

    assert_eq!(ask(&mut fixture, to(&focused, 40.0, 30.0, None)), DONE);
    assert_eq!(rect(&fixture, id), (40.0, 30.0, 64.0, 48.0));
    assert_eq!(ask(&mut fixture, sized(&focused, 320.0, 200.0)), DONE);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let configured = client.last_configure(toplevel).expect("a configure");
    assert_eq!(configured.size, (320, 200));
    client.ack_configure_and_attach(toplevel).expect("attached");
    fixture.roundtrip(&mut client).expect("a roundtrip");

    let sent = ask(&mut fixture, send(&focused, None, Some("fixture-2")));
    assert_eq!(sent, DONE);
    assert_eq!(rect(&fixture, id), (1320.0, 30.0, 64.0, 48.0));
    assert_eq!(fixture.state().windows().group(id), None);
    let unknown = ask(&mut fixture, send(&focused, Some(1), None));
    assert_eq!(code(unknown), Some(ErrorCode::NotFound));

    assert_eq!(ask(&mut fixture, maximize(StateChange::Toggle)), DONE);
    let mode = |fixture: &Fixture| fixture.state().windows().mode(id);
    assert_eq!(mode(&fixture), Some(WindowMode::Maximized));
    let refused = ask(&mut fixture, to(&focused, 0.0, 0.0, None));
    assert_eq!(code(refused), Some(ErrorCode::Refused));
    assert_eq!(ask(&mut fixture, maximize(StateChange::Off)), DONE);
    assert_eq!(mode(&fixture), Some(WindowMode::Normal));
    // Its client has taken neither size: the move goes with them.
    assert_eq!(ask(&mut fixture, to(&focused, 70.0, 80.0, None)), DONE);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client.ack_configure_and_attach(toplevel).expect("attached");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(rect(&fixture, id), (70.0, 80.0, 64.0, 48.0));

    let list = listed(&mut fixture);
    assert_eq!(list[0].workspace, None);
    assert_eq!(list[0].geometry.expect("placed").x, 70.0);
}

#[test]
fn the_exit_ends_the_session_where_the_backend_can() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut target = Target {
        state: fixture.state_mut(),
        exits: Some(0),
    };
    assert_eq!(answer(&mut target, Ask::SessionExit), DONE);
    assert_eq!(target.exits, Some(1), "at once: nothing to press twice");
    target.exits = None;
    let unsupported = answer(&mut target, Ask::SessionExit);
    assert_eq!(code(unsupported), Some(ErrorCode::Unsupported));
}

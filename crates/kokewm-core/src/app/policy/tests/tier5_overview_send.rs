// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: an open expo's sends of windows into other workspaces (m8-plan 3.3, W-O's O1;
//! m8-stage5-freeze 1.1, 1.2): KO's sample's group grid (mode 1, its tiles a quarter of the
//! output on a row) with a `drop` on its tile and key sends, as a host of the fifth stage (or
//! the copy's default tier) declares it, over four groups on a row of the grid, the host the
//! test plays. The press, the lift and the release; where a dropped window goes, with its
//! family; what the policy is told and what it is not; the focus; no transition; the check
//! just before a send; the ends that drop a lift; `kokectl`'s counts.
//!
//! O2's rows at the end: the lifted window drawn in front on the expo's path and out of its tile,
//! the thumbnails' flights and the frames they ask for. The C# host's `GroupWorkspaces` over a
//! send (its `Follow`, `Tag` and `Rejoin` with the homes) needs the default expo's drop, which
//! O3 declares.
//!
//! M8 R's rows at the very end: the host told after the focus moved, a window wider than its
//! output, a click's pressed window, a place held for a new size, the GROUP views alone, a
//! switch's slide left, a taskbar's answer kept apart from the expo's, and a flying window taken
//! nowhere; then their review's: a drop while an unmaximize or the policy's place waits, a
//! click's send on the GROUP views and without a drop, a wide window's dialog, and a flight the
//! fifth landed.

use koke_geom::{OutputPhysical, Point};
use koke_policy::contract::ui::UiAnimation;
use koke_policy::contract::{
    ChangeReason, Command, DeclareOverview, Event, GridCell, GroupDecl, GroupId as PolicyGroupId,
    ManageReply, OverviewAction, OverviewCommand, OverviewCommandKind, OverviewCustom,
    OverviewInput, OverviewModeId, OverviewNode, OverviewSend, OverviewSendTarget,
    OverviewSendWindow, OverviewTrigger, OverviewView, PolicyOutputId, Reply, RequestKind, Size,
    SnapEdge, ToPolicy, WindowState,
};
use koke_policy::contract::{DecorationMode, Rect as PolicyRect};
use koke_resource::retire::GpuPoint;
use koke_time::Clock as _;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::Hosted;
use super::tier4_overview_open::{batch, later, mode};
use super::tier5_cursors::ring;
use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::effects::{Effect, PassEffects, PassKind};
use crate::app::overview::declared::mode::ItemId;
use crate::app::overview::{End, Mode, Phase};
use crate::app::policy::bridge::policy_window;
use crate::app::policy::remote::RemoteLimits;
use crate::app::thumbnails::Resolved;
use crate::app::trial::{TrialPlace, Trials};
use crate::elements::declared::{NodeContent, SceneNode};
use crate::elements::scene::SceneSnapshot;
use crate::fx::{EffectKind, Started, TransitionDefaults, TransitionSpec};
use crate::testkit::client::{ClientToplevel, LayerSpec, SeatEvent, ShmContents, TestClient};
use crate::testkit::fixture::{Fixture, OutputSpec};
use crate::testkit::input_codes::{
    BTN_LEFT, BTN_RIGHT, KEY_A, KEY_DOWN, KEY_E, KEY_ESC, KEY_F1, KEY_F2, KEY_F4, KEY_LEFTALT,
    KEY_LEFTMETA, KEY_RIGHT, KEY_TAB,
};
use crate::testkit::log_capture::capture;
use crate::wm::WindowId;
use crate::wm::groups::GroupId;

const MODE: OverviewModeId = OverviewModeId(1);

fn send_action(window: OverviewSendWindow, to: OverviewSendTarget, follow: bool) -> OverviewAction {
    OverviewAction::SendWindow(OverviewSend {
        window: Some(window),
        to: Some(to),
        follow,
    })
}

/// KO's sample's group grid with a drop on its tile (`drop_follows`: and `follow`), and the
/// key sends of the window under the pointer: F1 into the third cell, F2 into the one to the
/// right, F4 into the third cell and follow it.
fn expo(drop_follows: bool) -> DeclareOverview {
    let mut expo = mode(1);
    let body = expo.body.as_mut().expect("a body");
    let key = |key: &str, to, follow| OverviewInput {
        on: OverviewTrigger::Key(key.into()),
        action: Some(send_action(OverviewSendWindow::UnderPointer, to, follow)),
    };
    body.inputs.extend([
        OverviewInput {
            on: OverviewTrigger::Drop(0),
            action: Some(send_action(
                OverviewSendWindow::Dragged,
                OverviewSendTarget::UnderPointer,
                drop_follows,
            )),
        },
        key("F1", OverviewSendTarget::Number(3), false),
        key("F2", OverviewSendTarget::Direction(SnapEdge::Right), false),
        key("F4", OverviewSendTarget::Number(3), true),
    ]);
    expo
}

/// A window of the desk: its frame's rectangle (x, y, width, height), its group, and its
/// parent among the windows before it.
#[derive(Copy, Clone)]
struct Spec {
    rect: (f64, f64, f64, f64),
    group: u32,
    parent: Option<usize>,
}

fn spec(x: f64, y: f64, group: u32) -> Spec {
    Spec {
        rect: (x, y, 64.0, 48.0),
        group,
        parent: None,
    }
}

/// kokeWM on `outputs` 1280x800 outputs side by side, a host of `version`, groups 1 to 4 on a
/// row of the grid (output 1 shows group 1, output 2 group 4), the windows of `specs` mapped
/// in order (the last one focused), and `modes` declared.
struct Desk {
    hosted: Hosted,
    client: TestClient,
    windows: Vec<(WindowId, ClientToplevel)>,
}

impl Desk {
    fn new(outputs: usize, version: u32, specs: &[Spec], modes: Vec<DeclareOverview>) -> Self {
        let spec = OutputSpec {
            mode: (1280, 800),
            scale: 120,
        };
        let mut fixture = Fixture::with_outputs(&vec![spec; outputs]).expect("a fixture");
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        let hosted = Hosted::speaking(fixture, RemoteLimits::default(), version);
        Self::on(hosted, specs, modes)
    }

    fn on(mut hosted: Hosted, specs: &[Spec], modes: Vec<DeclareOverview>) -> Self {
        let client = hosted.fixture.connect().expect("a client");
        let mut desk = Self {
            hosted,
            client,
            windows: Vec::new(),
        };
        for spec in specs {
            let parent = spec.parent.map(|at| desk.windows[at].1);
            let window = desk.map(spec.rect, parent);
            desk.windows.push(window);
        }
        let outputs = desk.hosted.fixture.output_ids();
        let groups = (1..=4)
            .map(|n| GroupDecl {
                id: PolicyGroupId(n),
                name: format!("{n}"),
                output: None,
                cell: Some(GridCell {
                    column: n - 1,
                    row: 0,
                }),
            })
            .collect();
        let mut commands = vec![Command::DeclareGroups(groups)];
        for (spec, (id, _)) in specs.iter().zip(&desk.windows) {
            commands.push(Command::SetGroup {
                id: policy_window(*id),
                group: Some(PolicyGroupId(spec.group)),
            });
        }
        for (output, group) in outputs.iter().zip([1, 4]) {
            commands.push(Command::ActivateGroup {
                output: PolicyOutputId(output.0),
                group: PolicyGroupId(group),
                transition: None,
            });
        }
        desk.hosted.send(commands);
        if !modes.is_empty() {
            desk.hosted.send(batch(modes));
        }
        let client = &mut desk.client;
        desk.hosted.fixture.roundtrip(client).expect("a roundtrip");
        desk.hosted.host.pending();
        desk
    }

    /// Maps a toplevel (a dialog of `parent`) the host places at `rect` with the focus.
    fn map(
        &mut self,
        (x, y, width, height): (f64, f64, f64, f64),
        parent: Option<ClientToplevel>,
    ) -> (WindowId, ClientToplevel) {
        let before: Vec<WindowId> = (self.hosted.fixture.state().windows().iter())
            .map(|(id, _)| id)
            .collect();
        let toplevel = self
            .client
            .create_toplevel_without_commit()
            .expect("a toplevel");
        if let Some(parent) = parent {
            self.client.set_parent(toplevel, parent).expect("a request");
        }
        self.client.commit(toplevel).expect("the initial commit");
        let client = &mut self.client;
        self.hosted.fixture.roundtrip(client).expect("a roundtrip");
        let request = self.hosted.request();
        assert!(matches!(request.kind, RequestKind::Manage { .. }));
        self.hosted.answer(
            &request,
            Reply::Manage(ManageReply {
                x,
                y,
                size: Some(Size { width, height }),
                state: WindowState::Normal,
                focus: true,
                decoration: DecorationMode::Client,
                open: None,
                group: None,
                tiled: koke_policy::contract::TiledEdges::NONE,
            }),
        );
        let client = &mut self.client;
        self.hosted.fixture.roundtrip(client).expect("a roundtrip");
        self.client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::Sparse {
                    width: width as i32,
                    height: height as i32,
                    stride: width as i32 * 4,
                },
            )
            .expect("attached");
        let client = &mut self.client;
        self.hosted.fixture.roundtrip(client).expect("a roundtrip");
        let id = (self.hosted.fixture.state().windows().iter())
            .map(|(id, _)| id)
            .find(|id| !before.contains(id))
            .expect("a new window");
        (id, toplevel)
    }

    fn fixture(&mut self) -> &mut Fixture {
        &mut self.hosted.fixture
    }

    fn id(&self, at: usize) -> WindowId {
        self.windows[at].0
    }

    fn phase(&self) -> Phase {
        self.hosted.fixture.state().overview_phase()
    }

    /// Super+E on output 1 opens the expo, which is then drawn once still (its hits).
    fn open(&mut self) {
        self.fixture().pointer_at(640.0, 400.0);
        self.fixture().key(KEY_LEFTMETA, true);
        self.fixture().key_combo(&[KEY_E]);
        self.fixture().key(KEY_LEFTMETA, false);
        let output = self.hosted.fixture.output_ids()[0];
        assert_eq!(
            self.hosted.fixture.state().overview_shown(),
            Some((Mode::Declared(MODE.0), output))
        );
        self.fixture().state_mut().overview_due(later(3000));
        self.draw();
        assert_eq!(self.phase(), Phase::Active);
    }

    /// The render path's frame of output 1 (the mode moves on, and its hits are this frame).
    fn draw(&mut self) {
        let output = self.hosted.fixture.output_ids()[0];
        let _scene = self.fixture().state_mut().scene_at(output, later(3000));
    }

    /// The global logical point where item `item`'s tile draws output 1's logical point
    /// (`x`, `y`), in the frame evaluated last.
    fn on_tile(&self, item: usize, x: f64, y: f64) -> (f64, f64) {
        let output = self.hosted.fixture.output_ids()[0];
        let open = (self.hosted.fixture.state())
            .open_declared(output)
            .expect("open");
        let node = (open.frame.as_ref().expect("a frame").draws().iter())
            .find(|n| n.item.is_some_and(|(i, _)| i == item))
            .expect("the item's node");
        let p: Point<f64, OutputPhysical> = node.map.map(Point::new(x, y)).expect("drawn");
        (p.x(), p.y())
    }

    /// The pointer presses at `from`, moves to `to` and lets go.
    fn drag(&mut self, from: (f64, f64), to: (f64, f64)) {
        self.fixture().pointer_at(from.0, from.1);
        self.fixture().button(BTN_LEFT, true);
        self.fixture().pointer_at(to.0, to.1);
        self.fixture().button(BTN_LEFT, false);
    }

    fn group(&self, at: usize) -> Option<GroupId> {
        self.hosted.fixture.state().windows().group(self.id(at))
    }

    fn origin(&self, at: usize) -> (f64, f64) {
        let rect = (self.hosted.fixture.state().windows().rect(self.id(at))).expect("placed");
        (rect.left(), rect.top())
    }

    /// The window changes the host was told since, with their reasons and modes.
    fn changes(&mut self) -> Vec<(WindowId, ChangeReason, Option<OverviewModeId>)> {
        let ids: Vec<WindowId> = self.windows.iter().map(|(id, _)| *id).collect();
        (self.hosted.host.pending().into_iter())
            .filter_map(|msg| match msg {
                ToPolicy::Event(Event::WindowChanged {
                    info,
                    reason,
                    overview,
                    ..
                }) => ids
                    .iter()
                    .find(|&&id| policy_window(id) == info.id)
                    .map(|&id| (id, reason, overview)),
                _ => None,
            })
            .collect()
    }

    fn sends(&self) -> (u64, u64) {
        self.hosted.fixture.state().overview_sends()
    }

    /// The open mode's choice on output 1.
    fn choice(&self) -> Option<usize> {
        let output = self.hosted.fixture.output_ids()[0];
        (self.hosted.fixture.state().open_declared(output)).map(|open| open.choice())
    }

    /// The requests the host was sent since, but none.
    fn requests(&mut self) -> Vec<RequestKind> {
        (self.hosted.host.pending().into_iter())
            .filter_map(|msg| match msg {
                ToPolicy::Request(request) => Some(request.kind),
                _ => None,
            })
            .collect()
    }
}

fn near(a: (f64, f64), b: (f64, f64)) -> bool {
    (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).abs() < 1e-6
}

/// m8-plan 3.3: a window pressed in its tile, carried past the lift's distance and let go on
/// the third tile goes into that tile's group, the point it was held by under the release
/// (the user's Q9, recommendation (a)); the expo stays open (Q8 (a)); a host of the fifth
/// stage is told `WindowChanged{INTERACTIVE}` with the mode; kokectl counts the send.
#[test]
fn a_window_dropped_on_another_tile_goes_into_its_group_and_the_expo_stays_open() {
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1), spec(400.0, 300.0, 2)],
        vec![expo(false)],
    );
    d.open();
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 600.0, 400.0);
    d.drag(held, to);
    assert_eq!(d.group(0), Some(GroupId(3)));
    assert!(near(d.origin(0), (568.0, 376.0)), "{:?}", d.origin(0));
    assert_eq!(d.phase(), Phase::Active, "the expo stays open");
    assert_eq!(
        d.changes(),
        [(d.id(0), ChangeReason::Interactive, Some(MODE))]
    );
    assert_eq!(d.sends(), (1, 0));
    assert_eq!(d.group(1), Some(GroupId(2)), "the other window stays");
}

/// m8-stage5-freeze 1.1: a press that does not lift is the tile's click, at the release: it
/// asks nothing until the release, then shows the window under the press; a press on no window
/// shows the tile's group.
#[test]
fn a_press_that_does_not_lift_clicks_at_the_release() {
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1), spec(400.0, 300.0, 2)],
        vec![expo(false)],
    );
    d.open();
    d.hosted.host.pending();
    let held = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(held.0, held.1);
    d.fixture().button(BTN_LEFT, true);
    d.fixture().pointer_at(held.0 + 7.9, held.1);
    let asked = |d: &mut Desk| {
        (d.hosted.host.pending().into_iter())
            .filter_map(|msg| match msg {
                ToPolicy::Request(request) => Some(request.kind),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(asked(&mut d), [], "nothing at the press");
    d.fixture().button(BTN_LEFT, false);
    let a = policy_window(d.id(0));
    assert!(
        matches!(asked(&mut d)[..], [RequestKind::Activate { id, .. }] if id == a),
        "the window under the press shown at the release"
    );
    assert_eq!(d.group(0), Some(GroupId(1)));
    assert_eq!(d.sends(), (0, 0));

    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
    d.open();
    d.hosted.host.pending();
    let empty = d.on_tile(2, 900.0, 600.0);
    d.drag(empty, (empty.0 + 20.0, empty.1));
    assert_eq!(asked(&mut d), [], "moved past the distance: no click");
    d.drag(empty, empty);
    assert!(
        matches!(
            asked(&mut d)[..],
            [RequestKind::ActivateGroup {
                group: PolicyGroupId(3),
                ..
            }]
        ),
        "the tile's group"
    );
}

/// m8-stage5-freeze 1.1: the click at the release chooses the pressed tile's item, not the
/// choice the keys left: with `pointer_chooses` off (no hover chose the tile first), a press
/// and its release on an empty part of the third tile show that tile's group while the keys
/// chose the second.
#[test]
fn a_click_at_the_release_shows_the_pressed_tile_not_the_keys_choice() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![still_expo()]);
    d.open();
    d.fixture().key_combo(&[KEY_RIGHT]);
    assert_eq!(d.choice(), Some(1), "the keys chose the second tile");
    d.hosted.host.pending();
    let empty = d.on_tile(2, 900.0, 600.0);
    d.drag(empty, empty);
    let asked = d.requests();
    assert!(
        matches!(
            asked[..],
            [RequestKind::ActivateGroup {
                group: PolicyGroupId(3),
                ..
            }]
        ),
        "the pressed tile's group: {asked:?}"
    );
    assert_eq!(d.choice(), Some(2));
}

/// J-8451: a lift let go off the tiles (on a hole of the grid: group 4 in the fifth column), or
/// off the mode's output (onto another output), sends nothing and tells nothing.
#[test]
fn a_lift_let_go_off_the_tiles_or_the_output_changes_nothing() {
    let mut d = Desk::new(2, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
    let groups = [(1, 0), (2, 1), (3, 2), (4, 4)]
        .into_iter()
        .map(|(n, column)| GroupDecl {
            id: PolicyGroupId(n),
            name: format!("{n}"),
            output: None,
            cell: Some(GridCell { column, row: 0 }),
        })
        .collect();
    d.hosted.send(vec![Command::DeclareGroups(groups)]);
    d.open();
    let held = d.on_tile(0, 132.0, 124.0);
    let off_the_tiles = (900.0, 400.0);
    let output = d.hosted.fixture.output_ids()[0];
    let open = (d.hosted.fixture.state().open_declared(output)).expect("open");
    let draws = open.frame.as_ref().expect("a frame").draws();
    let hit = (draws.iter()).any(|n| {
        n.drawn_at(Point::new(off_the_tiles.0, off_the_tiles.1))
            .is_some()
    });
    assert!(!hit, "a point off the tiles");
    d.drag(held, off_the_tiles);
    d.drag(held, (1900.0, 400.0));
    assert_eq!(d.group(0), Some(GroupId(1)));
    assert_eq!(d.origin(0), (100.0, 100.0));
    assert_eq!(d.changes(), []);
    assert_eq!(d.sends(), (0, 0));
    assert_eq!(d.phase(), Phase::Active);
}

/// J-8451: while a window is lifted, a declared key does nothing, another button is no press,
/// and Escape (which the mode declares as `close`) closes the mode without a send; so does the
/// opening binding.
#[test]
fn escape_and_the_toggle_close_a_lift_without_a_send() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
    d.open();
    let output = d.hosted.fixture.output_ids()[0];
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 600.0, 400.0);
    let choice = |d: &Desk| {
        (d.hosted.fixture.state().open_declared(output))
            .expect("open")
            .choice()
    };
    for close in [KEY_ESC, KEY_E] {
        if d.phase() != Phase::Active {
            d.fixture().state_mut().overview_due(later(9000));
            d.open();
        }
        d.fixture().pointer_at(held.0, held.1);
        d.fixture().button(BTN_LEFT, true);
        d.fixture().pointer_at(to.0, to.1);
        let chosen = choice(&d);
        d.fixture().key_combo(&[KEY_RIGHT]);
        assert_eq!(choice(&d), chosen, "a declared key does nothing");
        d.fixture().button(BTN_RIGHT, true);
        d.fixture().button(BTN_RIGHT, false);
        assert_eq!(d.phase(), Phase::Active, "another button is no press");
        if close == KEY_E {
            d.fixture().key(KEY_LEFTMETA, true);
            d.fixture().key_combo(&[KEY_E]);
            d.fixture().key(KEY_LEFTMETA, false);
        } else {
            d.fixture().key_combo(&[KEY_ESC]);
        }
        assert!(matches!(d.phase(), Phase::Closing(_)), "{close}");
        d.fixture().button(BTN_LEFT, false);
        assert_eq!(d.group(0), Some(GroupId(1)), "{close}");
        assert_eq!(d.changes(), [], "{close}");
    }
    assert_eq!(d.sends(), (0, 0));
}

/// m8-plan 3.3's ends: the lock, the VT, a device rebuild, the groups declared anew and the CPU
/// watch's stop end the mode at once and its lift with no send; the lifted window's unmap drops
/// the lift.
#[test]
fn the_ends_and_the_window_s_unmap_drop_a_lift_without_a_send() {
    for end in 0..6 {
        let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
        d.open();
        let held = d.on_tile(0, 132.0, 124.0);
        let to = d.on_tile(2, 600.0, 400.0);
        d.fixture().pointer_at(held.0, held.1);
        d.fixture().button(BTN_LEFT, true);
        d.fixture().pointer_at(to.0, to.1);
        let state = d.fixture().state_mut();
        match end {
            0 => state.end_overview(End::Lock),
            1 => state.end_overview(End::VtLeft),
            2 => state.effects_device_lost(),
            3 => state.end_overview(End::CpuBudget),
            4 => {
                let groups = (1..=3)
                    .map(|n| GroupDecl {
                        id: PolicyGroupId(n),
                        name: format!("{n}"),
                        output: None,
                        cell: Some(GridCell {
                            column: n - 1,
                            row: 0,
                        }),
                    })
                    .collect();
                d.hosted.send(vec![Command::DeclareGroups(groups)]);
            }
            _ => {
                let toplevel = d.windows[0].1;
                d.client.unmap(toplevel).expect("unmapped");
                let client = &mut d.client;
                d.hosted.fixture.roundtrip(client).expect("a roundtrip");
            }
        }
        if end < 5 {
            assert_eq!(d.phase(), Phase::Inactive, "end {end}");
        }
        d.fixture().button(BTN_LEFT, false);
        assert_eq!(d.sends(), (0, 0), "end {end}");
        let sent = d
            .changes()
            .into_iter()
            .any(|(_, reason, _)| reason == ChangeReason::Interactive);
        assert!(!sent, "end {end}");
        if end < 5 {
            assert_eq!(d.group(0), Some(GroupId(1)), "end {end}");
        }
    }
}

/// J-8440, J-8451: the policy moves the lifted window onto another output: the check just
/// before the send finds it there and sends nothing, with one DEBUG line of the window's id and
/// the reason alone; kokectl counts it.
#[test]
fn a_window_moved_off_the_mode_s_output_while_lifted_is_not_sent() {
    let mut d = Desk::new(2, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
    d.open();
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 600.0, 400.0);
    d.fixture().pointer_at(held.0, held.1);
    d.fixture().button(BTN_LEFT, true);
    d.fixture().pointer_at(to.0, to.1);
    let a = policy_window(d.id(0));
    d.hosted.send(vec![Command::Place {
        id: a,
        rect: PolicyRect {
            x: 1500.0,
            y: 100.0,
            width: 64.0,
            height: 48.0,
        },
        transition: None,
    }]);
    d.hosted.host.pending();
    let ((), log) = capture(|| d.fixture().button(BTN_LEFT, false));
    assert_eq!(d.group(0), Some(GroupId(1)));
    assert_eq!(d.changes(), []);
    assert_eq!(d.sends(), (0, 1));
    let lines = log.lines("an overview send not sent");
    assert_eq!(lines.len(), 1, "{log:?}");
    let fields: Vec<&str> = lines[0].written_fields().map(|(name, _)| name).collect();
    assert_eq!(fields, ["window", "reason"]);
    assert_eq!(
        lines[0].field("reason").map(|r| r.trim_matches('"')),
        Some("the window is on another output than the mode's")
    );
}

/// J-8444: a drop where the window is (its group, its place) tells nothing and counts nothing;
/// one into its own tile elsewhere moves it in its group (Q9 (a)) and tells it.
#[test]
fn a_send_that_changes_nothing_tells_nothing() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
    d.open();
    let held = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(held.0, held.1);
    d.fixture().button(BTN_LEFT, true);
    d.fixture().pointer_at(held.0 + 30.0, held.1);
    d.fixture().pointer_at(held.0, held.1);
    d.fixture().button(BTN_LEFT, false);
    assert_eq!(d.origin(0), (100.0, 100.0));
    assert_eq!(d.changes(), []);
    assert_eq!(d.sends(), (0, 0));
    let elsewhere = d.on_tile(0, 532.0, 324.0);
    d.drag(held, elsewhere);
    assert_eq!(d.group(0), Some(GroupId(1)));
    assert!(near(d.origin(0), (500.0, 300.0)), "{:?}", d.origin(0));
    assert_eq!(
        d.changes(),
        [(d.id(0), ChangeReason::Interactive, Some(MODE))]
    );
}

/// The user's Q9 table, recommendation (a): a maximized window dropped on another tile goes into
/// its group at its place and size; a key's send keeps a window's place (F1: the third cell, F2:
/// the cell to the right, holes and edges as the grid's).
#[test]
fn a_maximized_window_and_a_key_s_send_keep_their_places() {
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1), spec(700.0, 100.0, 1)],
        vec![expo(false)],
    );
    let b = policy_window(d.id(1));
    d.hosted.send(vec![Command::SetState {
        id: b,
        state: WindowState::Maximized,
        transition: None,
    }]);
    let client = &mut d.client;
    d.hosted.fixture.roundtrip(client).expect("a roundtrip");
    let toplevel = d.windows[1].1;
    let (w, h) = d.client.last_configure(toplevel).expect("a configure").size;
    d.client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::Sparse {
                width: w,
                height: h,
                stride: w * 4,
            },
        )
        .expect("attached");
    let client = &mut d.client;
    d.hosted.fixture.roundtrip(client).expect("a roundtrip");
    let maximized = d.hosted.fixture.state().windows().rect(d.id(1));
    assert_eq!(
        maximized.map(|r| (r.width(), r.height())),
        Some((1280.0, 800.0))
    );
    d.open();
    let held = d.on_tile(0, 30.0, 700.0);
    let to = d.on_tile(1, 600.0, 400.0);
    d.drag(held, to);
    assert_eq!(d.group(1), Some(GroupId(2)), "the maximized window sent");
    assert_eq!(d.hosted.fixture.state().windows().rect(d.id(1)), maximized);

    let over = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(over.0, over.1);
    d.fixture().key_combo(&[KEY_F1]);
    assert_eq!(d.group(0), Some(GroupId(3)), "F1: the third cell");
    assert_eq!(d.origin(0), (100.0, 100.0));
    // Its flight lands in the frame drawn after its end: a flying window is taken nowhere (M8 R
    // C4-4).
    d.draw();
    let over = d.on_tile(2, 132.0, 124.0);
    d.fixture().pointer_at(over.0, over.1);
    d.fixture().key_combo(&[KEY_F2]);
    assert_eq!(d.group(0), Some(GroupId(4)), "F2: the cell to the right");
    d.fixture().key_combo(&[KEY_F2]);
    assert_eq!(d.group(0), Some(GroupId(4)), "past the grid's edge: none");
    assert_eq!(d.origin(0), (100.0, 100.0));
    assert_eq!(d.sends(), (3, 0));
}

/// The user's Q9 table, recommendation (a): a window a move's drop snapped to a part of its
/// output (at its own size, but in a zone's place) goes into the group it is dropped on and
/// keeps its place. (A maximized window fills its output: its place is the same either way.)
#[test]
fn a_snapped_window_dropped_keeps_its_place() {
    let mut d = Desk::new(1, 5, &[spec(900.0, 100.0, 1)], vec![expo(false)]);
    let id = d.id(0);
    // As a move's drop into a zone leaves it (`app::interactive`).
    d.fixture()
        .state_mut()
        .windows
        .set_snapped(id, Some(crate::wm::ops::TiledEdges::NONE));
    d.open();
    let held = d.on_tile(0, 932.0, 124.0);
    let to = d.on_tile(1, 300.0, 400.0);
    d.drag(held, to);
    assert_eq!(d.group(0), Some(GroupId(2)));
    assert_eq!(d.origin(0), (900.0, 100.0), "its place kept");
    assert_eq!(d.changes(), [(id, ChangeReason::Interactive, Some(MODE))]);
}

/// The user's Q10, recommendation (a) (J-8448): the focused window sent into a group its
/// output does not show leaves the focus to the output's front shown window, and the host is
/// told; once the expo closes, the keys go there. With `follow`, its group is asked for and
/// shown (Q8 (b)'s form), and the window takes the focus back then (the focus is never on a
/// window that does not show, the window manager's invariant).
#[test]
fn the_focus_goes_to_the_front_shown_window_and_follow_keeps_it() {
    let specs = [spec(700.0, 100.0, 1), spec(100.0, 100.0, 1)];
    let mut d = Desk::new(1, 5, &specs, vec![expo(false)]);
    let (c, a) = (d.id(0), d.id(1));
    assert_eq!(d.hosted.fixture.state().windows().focus(), Some(a));
    d.open();
    d.hosted.host.pending();
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 600.0, 400.0);
    d.drag(held, to);
    assert_eq!(d.hosted.fixture.state().windows().focus(), Some(c));
    let focused: Vec<Event> = (d.hosted.host.pending().into_iter())
        .filter_map(|msg| match msg {
            ToPolicy::Event(event @ Event::FocusChanged(_)) => Some(event),
            _ => None,
        })
        .collect();
    assert_eq!(focused, [Event::FocusChanged(Some(policy_window(c)))]);
    d.fixture().key_combo(&[KEY_ESC]);
    d.fixture().state_mut().overview_due(later(9000));
    assert_eq!(d.phase(), Phase::Inactive);
    assert_eq!(d.hosted.fixture.state().windows().focus(), Some(c));

    let mut d = Desk::new(1, 5, &specs, vec![expo(false)]);
    let (c, a) = (d.id(0), d.id(1));
    d.open();
    d.hosted.host.pending();
    let over = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(over.0, over.1);
    d.fixture().key_combo(&[KEY_F4]);
    assert_eq!(d.group(1), Some(GroupId(3)));
    assert_eq!(
        d.hosted.fixture.state().windows().focus(),
        Some(c),
        "until its group shows"
    );
    let request = d.hosted.request();
    assert!(matches!(
        request.kind,
        RequestKind::ActivateGroup {
            group: PolicyGroupId(3),
            mode: Some(MODE),
            ..
        }
    ));
    d.hosted.answer(
        &request,
        Reply::ActivateGroup(koke_policy::contract::ActivateGroupReply {
            allow: true,
            transition: None,
        }),
    );
    d.fixture().state_mut().overview_due(later(9000));
    assert_eq!(d.phase(), Phase::Inactive, "closed on it");
    let output = d.hosted.fixture.output_ids()[0];
    let state = d.hosted.fixture.state();
    assert_eq!(state.windows().shown_group(output), Some(GroupId(3)));
    assert_eq!(state.windows().focus(), Some(a), "back on the window sent");
}

/// The user's Q11, recommendation (a) (J-8450): a dialog lifted takes its parent and its other
/// dialog along into the group, each moved by as much; a window of no family stays.
#[test]
fn a_dialog_lifted_takes_its_family_along() {
    let specs = [
        spec(100.0, 100.0, 1),
        Spec {
            rect: (120.0, 130.0, 64.0, 48.0),
            group: 1,
            parent: Some(0),
        },
        Spec {
            rect: (300.0, 200.0, 64.0, 48.0),
            group: 1,
            parent: Some(0),
        },
        spec(700.0, 100.0, 1),
    ];
    let mut d = Desk::new(1, 5, &specs, vec![expo(false)]);
    assert_eq!(
        d.hosted.fixture.state().windows().parent(d.id(1)),
        Some(d.id(0))
    );
    d.open();
    let held = d.on_tile(0, 152.0, 154.0);
    let to = d.on_tile(2, 452.0, 254.0);
    d.drag(held, to);
    for at in 0..3 {
        assert_eq!(d.group(at), Some(GroupId(3)), "window {at}");
    }
    assert!(near(d.origin(0), (400.0, 200.0)), "{:?}", d.origin(0));
    assert!(near(d.origin(1), (420.0, 230.0)), "{:?}", d.origin(1));
    assert!(near(d.origin(2), (600.0, 300.0)), "{:?}", d.origin(2));
    assert_eq!(d.group(3), Some(GroupId(1)));
    let mut told: Vec<WindowId> = d.changes().into_iter().map(|(id, ..)| id).collect();
    told.sort();
    let mut family = vec![d.id(0), d.id(1), d.id(2)];
    family.sort();
    assert_eq!(told, family, "each told once");
    assert_eq!(d.sends(), (1, 0));
}

/// J-8449: a send out of the shown group and one into it start no minimize or restore
/// transition (the windows' own transitions fade here), and count nothing in the effects'
/// trials and budgets nor in the CPU watch.
#[test]
fn a_send_starts_no_transition() {
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1), spec(400.0, 300.0, 2)],
        vec![expo(false)],
    );
    let mut fading = TransitionDefaults::AT_ONCE;
    fading.set(
        crate::fx::Trigger::Minimize,
        Some(TransitionSpec {
            effect: EffectKind::Fade,
            duration: std::time::Duration::from_millis(200),
            curve: koke_anim::Curve::wf_linear(),
            params: None,
        }),
    );
    d.fixture().state_mut().set_transition_defaults(fading);
    d.open();
    let counted = |d: &Desk| {
        let state = d.hosted.fixture.state();
        (
            state.effects().status(),
            state.fx.cpu_watch().windows(),
            state.overview_cpu_windows(),
        )
    };
    let before = counted(&d);
    let out = d.on_tile(0, 132.0, 124.0);
    d.drag(out, d.on_tile(2, 600.0, 400.0));
    let into = d.on_tile(1, 432.0, 324.0);
    d.drag(into, d.on_tile(0, 600.0, 400.0));
    assert_eq!(
        (d.group(0), d.group(1)),
        (Some(GroupId(3)), Some(GroupId(1)))
    );
    assert_eq!(counted(&d), before, "nothing counted");
    let fx = &d.hosted.fixture.state().fx;
    assert_eq!(
        fx.started(d.id(0)),
        Started::AtOnce,
        "out of the shown group"
    );
    assert_eq!(fx.started(d.id(1)), Started::AtOnce, "into the shown group");
}

/// m8-plan 3.3 and 4 (J-8413): the copy's default tier's expo, written by a host of the fifth
/// stage with the default package's drop, sends as the declared one does while a host of the
/// second or third stage (an M6 SDK's) or of the fourth (an M7 SDK's) speaks: kokeWM applies
/// the send, and the host is told `WindowChanged{INTERACTIVE}` without the mode (version 5's;
/// plan 3.3's row "a stage-4 connection gets no `overview`"), the form a move's drop into a
/// workspace has.
#[test]
fn the_copy_s_expo_sends_for_a_host_of_the_second_third_or_fourth_stage() {
    let state = tempfile::tempdir().expect("a state directory");
    let mut first = Fixture::new().expect("a fixture");
    first.state_mut().start_last_good(Some(state.path()));
    let mut writer = Hosted::speaking(first, RemoteLimits::default(), 5);
    let mut package = super::tier4::whole_default_package();
    for command in &mut package {
        if let Command::DeclareOverview(declare) = command
            && let Some(body) = declare.body.as_mut()
            && body.source == koke_policy::contract::OverviewSource::GroupGrid
        {
            body.inputs.push(OverviewInput {
                on: OverviewTrigger::Drop(0),
                action: Some(send_action(
                    OverviewSendWindow::Dragged,
                    OverviewSendTarget::UnderPointer,
                    false,
                )),
            });
        }
    }
    writer.send(package);
    assert!(super::tier4::written(&mut writer, 1), "the copy written");
    drop(writer);

    for version in [2, 3, 4] {
        let mut fixture = Fixture::new().expect("a fixture");
        fixture.state_mut().start_last_good(Some(state.path()));
        fixture.state_mut().start_effects(Trials::open(TrialPlace {
            state: None,
            bypass: true,
            build: None,
        }));
        let hosted = Hosted::speaking(fixture, RemoteLimits::default(), version);
        let mut d = Desk::on(hosted, &[spec(100.0, 100.0, 1)], Vec::new());
        d.open();
        let held = d.on_tile(0, 132.0, 124.0);
        let to = d.on_tile(2, 600.0, 400.0);
        d.drag(held, to);
        assert_eq!(d.group(0), Some(GroupId(3)), "version {version}");
        assert_eq!(
            d.changes(),
            [(d.id(0), ChangeReason::Interactive, None)],
            "version {version}"
        );
    }
}

/// m8-stage5-freeze 6.2's (iii) (J-8439; J-8658's switch): the host of the fifth stage is
/// replaced by one of the fourth while its expo is open and a window is lifted in it. The mode
/// goes on as it was declared, the lift with it: the window let go on the third tile goes into
/// that tile's group, and the host of the fourth stage is told `WindowChanged{INTERACTIVE}`
/// without the mode (version 5's).
#[test]
fn a_lift_goes_on_through_a_switch_to_a_host_of_the_fourth_stage_which_is_told_without_the_mode() {
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1), spec(400.0, 300.0, 2)],
        vec![expo(false)],
    );
    d.open();
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 600.0, 400.0);
    d.fixture().pointer_at(held.0, held.1);
    d.fixture().button(BTN_LEFT, true);
    d.fixture().pointer_at(to.0, to.1);
    super::tier4_overviews::reconnect(&mut d.hosted, 4);
    assert_eq!(
        d.phase(),
        Phase::Active,
        "the expo goes on through the switch"
    );
    d.fixture().button(BTN_LEFT, false);
    assert_eq!(d.group(0), Some(GroupId(3)), "the lifted window is sent");
    assert_eq!(
        d.changes(),
        [(d.id(0), ChangeReason::Interactive, None)],
        "the host of the fourth stage is told without the mode"
    );
    assert_eq!(d.sends(), (1, 0));
    assert_eq!(d.group(1), Some(GroupId(2)), "the other window stays");
}

/// J-8096: a window kokeWM moved off a monitor that went keeps its home when an expo on the
/// output it went to sends it into another workspace (a group's change and a place on the same
/// output). Bringing it home when the monitor comes back, into its workspace there, is the
/// policy's (`GroupWorkspaces.Rejoin` with the C# host: O3's, with the default expo's drop).
#[test]
fn a_window_sent_while_its_monitor_is_away_keeps_its_home() {
    let mut d = Desk::new(2, 5, &[spec(1500.0, 100.0, 4)], vec![expo(false)]);
    let right = d.hosted.fixture.output_ids()[1];
    d.hosted.fixture.remove_output(right);
    let client = &mut d.client;
    d.hosted.fixture.roundtrip(client).expect("a roundtrip");
    let home = |d: &Desk| d.hosted.fixture.state().windows().home(d.id(0)).cloned();
    let before = home(&d);
    assert!(before.is_some(), "moved off its monitor");
    assert_eq!(d.group(0), Some(GroupId(4)));
    let (x, y) = d.origin(0);
    d.open();
    let held = d.on_tile(3, x + 32.0, y + 24.0);
    let to = d.on_tile(1, 600.0, 400.0);
    d.drag(held, to);
    assert_eq!(d.group(0), Some(GroupId(2)));
    assert!(near(d.origin(0), (568.0, 376.0)), "{:?}", d.origin(0));
    assert_eq!(home(&d), before, "kept through the send");
}

/// m8-stage5-freeze 1.2 (`follow` on a drop too: the user's Q8 (b)'s form): a drop that follows
/// sends the window, then asks for its group as `show_group` does (the cause EXPO, the mode's
/// id) and closes on it once the policy lets it show.
#[test]
fn a_drop_that_follows_shows_its_group_and_closes() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![expo(true)]);
    d.open();
    d.hosted.host.pending();
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 600.0, 400.0);
    d.drag(held, to);
    assert_eq!(d.group(0), Some(GroupId(3)));
    let request = d.hosted.request();
    assert!(matches!(
        request.kind,
        RequestKind::ActivateGroup {
            group: PolicyGroupId(3),
            cause: koke_policy::contract::GroupSwitchCause::Expo,
            mode: Some(MODE),
            ..
        }
    ));
    d.hosted.answer(
        &request,
        Reply::ActivateGroup(koke_policy::contract::ActivateGroupReply {
            allow: true,
            transition: None,
        }),
    );
    d.fixture().state_mut().overview_due(later(9000));
    assert_eq!(d.phase(), Phase::Inactive);
    let output = d.hosted.fixture.output_ids()[0];
    let state = d.hosted.fixture.state();
    assert_eq!(state.windows().shown_group(output), Some(GroupId(3)));
    assert_eq!(state.windows().focus(), Some(d.id(0)));
}

// O2: the lifted window's drawing and the flights (m8-plan 3.3; J-8441, J-8442).

/// KO's expo with the drop (`expo(false)`), its choice left to keys (no hover) and its motions
/// at once: what moves once it is open is the flights alone.
fn still_expo() -> DeclareOverview {
    let mut expo = expo(false);
    let body = expo.body.as_mut().expect("a body");
    body.pointer_chooses = false;
    body.open_animation = Some(UiAnimation::None);
    expo
}

impl Desk {
    /// The render path's frame of output 1 for `ms` from now.
    fn scene(&mut self, ms: u64) -> SceneSnapshot {
        let output = self.hosted.fixture.output_ids()[0];
        self.fixture().state_mut().scene_at(output, later(ms))
    }

    /// Super+E opens the expo on output 1, moved on and drawn for `ms` from now.
    fn open_at(&mut self, ms: u64) {
        self.fixture().pointer_at(640.0, 400.0);
        self.fixture().key(KEY_LEFTMETA, true);
        self.fixture().key_combo(&[KEY_E]);
        self.fixture().key(KEY_LEFTMETA, false);
        self.fixture().state_mut().overview_due(later(ms));
        let _scene = self.scene(ms);
        assert_eq!(self.phase(), Phase::Active);
    }

    /// Whether output 1 asks for another frame for its mode.
    fn needs_frame(&self) -> bool {
        let output = self.hosted.fixture.output_ids()[0];
        self.hosted.fixture.state().overview_needs_frame(output)
    }

    /// The windows `node` draws from thumbnails, front to back.
    fn windows_of(&self, node: &SceneNode) -> Vec<WindowId> {
        let NodeContent::Thumbnails { windows, .. } = &node.content else {
            panic!("thumbnails");
        };
        let state = self.hosted.fixture.state();
        (windows.iter())
            .map(|w| {
                (state.windows().iter())
                    .map(|(id, _)| id)
                    .find(|&id| {
                        state
                            .windows()
                            .get(id)
                            .is_some_and(|x| *x.window() == w.window)
                    })
                    .expect("a window of the desk")
            })
            .collect()
    }

    /// The node of `nodes` (after the first `skip`) that draws group `group`'s tile.
    fn tile<'a>(&self, nodes: &'a [SceneNode], skip: usize, group: u32) -> &'a SceneNode {
        let output = self.hosted.fixture.output_ids()[0];
        let open = (self.hosted.fixture.state())
            .open_declared(output)
            .expect("open");
        let draws = open.frame.as_ref().expect("a frame").draws();
        let node = (draws.iter())
            .find(|n| {
                n.item
                    .is_some_and(|(_, item)| item == ItemId::Group(GroupId(group)))
            })
            .expect("the group's node");
        (nodes.iter().skip(skip))
            .find(|n| same_rows(&n.map, &node.map))
            .expect("its tile in the scene")
    }
}

fn same_rows(
    a: &koke_geom::Homography<OutputPhysical, OutputPhysical>,
    b: &koke_geom::Homography<OutputPhysical, OutputPhysical>,
) -> bool {
    (a.rows().iter().flatten())
        .zip(b.rows().iter().flatten())
        .all(|(x, y)| (x - y).abs() < 1e-9)
}

/// m8-plan 3.3 (J-8442): a lifted window is drawn in front of the tiles from its thumbnail, on
/// the expo's path (the frame uses the expo's trial and its passes the expo's budget, not the
/// switcher's), the point the press held under the pointer, and left out of its tile, whose
/// other window stays; it is hit nowhere (the tile under it is), and only the mode's output
/// draws it.
#[test]
fn a_lifted_window_is_drawn_in_front_on_the_expo_s_path_and_out_of_its_tile() {
    let mut d = Desk::new(
        2,
        5,
        &[spec(100.0, 100.0, 1), spec(400.0, 300.0, 1)],
        vec![expo(false)],
    );
    d.open();
    let outputs = d.hosted.fixture.output_ids();
    let held = d.on_tile(0, 132.0, 124.0);
    let over = d.on_tile(1, 600.0, 400.0);
    d.fixture().pointer_at(held.0, held.1);
    d.fixture().button(BTN_LEFT, true);
    d.fixture().pointer_at(over.0, over.1);
    let (a, b) = (d.id(0), d.id(1));
    let scene = d.scene(3000);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(nodes.len(), 5, "the four tiles and the lifted window");
    assert_eq!(d.windows_of(&nodes[0]), [a], "in front");
    assert_eq!(d.windows_of(d.tile(nodes, 1, 1)), [b], "out of its tile");
    let under = nodes[0].map.map(Point::new(132.0, 124.0)).expect("drawn");
    assert!(
        near((under.x(), under.y()), over),
        "the held point under the pointer: {under:?}"
    );
    drop(scene);
    let state = d.fixture().state_mut();
    state.declared_thumbnails_resolved(
        outputs[0],
        Resolved {
            drew: true,
            drew_layers: false,
            pending: false,
            pictured: Vec::new(),
        },
    );
    let used = state
        .effect_uses
        .submitted(outputs[0], GpuPoint::new(1), &[]);
    assert_eq!(
        used.effects.into_iter().collect::<Vec<_>>(),
        [Effect::Expo],
        "the expo's trial alone"
    );
    assert_eq!(
        state.effect_uses.take(outputs[0], GpuPoint::new(1)).passes,
        PassEffects::default()
            .with(PassKind::Layer, Effect::Expo)
            .with(PassKind::MipGen, Effect::Expo),
        "the expo's budget alone"
    );
    let hits = (d.hosted.fixture.state())
        .declared_overview_hits(outputs[0])
        .expect("the hits");
    assert_eq!(hits.frame().nodes.len(), 4, "the tiles alone");
    let hit = hits.hit(Point::new(over.0, over.1)).expect("a tile");
    assert_eq!(
        hit.item.map(|(_, item)| item),
        Some(ItemId::Group(GroupId(2))),
        "the tile under it"
    );
    let other = d.fixture().state_mut().scene_at(outputs[1], later(3000));
    assert!(other.declared.is_none(), "the other output draws no mode");
}

/// J-8441: a window dropped where its new tile cannot draw it (let go at the tile's bottom
/// right corner, it is kept inside the output) flies from where it was let go to where the tile
/// draws it, drawn in front on its way (the tile leaves it out); the output asks for frames
/// while it flies, and no more once it landed in its tile.
#[test]
fn a_dropped_window_flies_to_its_tile_and_frames_stop_once_it_landed() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![still_expo()]);
    d.open_at(1);
    let a = d.id(0);
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 1270.0, 790.0);
    d.drag(held, to);
    assert_eq!(d.group(0), Some(GroupId(3)));
    assert!(
        near(d.origin(0), (1216.0, 752.0)),
        "kept inside: {:?}",
        d.origin(0)
    );
    let scene = d.scene(16);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(d.windows_of(&nodes[0]), [a], "flying");
    assert_eq!(d.windows_of(d.tile(nodes, 1, 3)), [], "not yet in its tile");
    drop(scene);
    assert!(d.needs_frame(), "frames while it flies");
    let scene = d.scene(3000);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(nodes.len(), 4, "landed");
    assert_eq!(d.windows_of(d.tile(nodes, 0, 3)), [a], "in its tile");
    drop(scene);
    assert!(!d.needs_frame(), "no frame once it landed");
}

/// J-8441: a window dropped where its new tile draws it (the point it was held by kept under
/// the release, the default expo's tiles a translation apart) has nothing to fly: it is in its
/// tile at once, and the output asks for no frame.
#[test]
fn a_window_dropped_where_its_tile_draws_it_flies_nowhere() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![still_expo()]);
    d.open_at(1);
    let a = d.id(0);
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 600.0, 400.0);
    d.drag(held, to);
    assert_eq!(d.group(0), Some(GroupId(3)));
    let scene = d.scene(16);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(nodes.len(), 4, "nothing flies");
    assert_eq!(d.windows_of(d.tile(nodes, 0, 3)), [a], "in its tile");
    drop(scene);
    assert!(!d.needs_frame());
}

/// m8-plan 3.3 (J-8451): a lift let go off the tiles changes nothing and flies back from where
/// it was let go into its own tile.
#[test]
fn a_lift_let_go_off_the_tiles_flies_back_to_its_tile() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![still_expo()]);
    let groups = [(1, 0), (2, 1), (3, 2), (4, 4)]
        .into_iter()
        .map(|(n, column)| GroupDecl {
            id: PolicyGroupId(n),
            name: format!("{n}"),
            output: None,
            cell: Some(GridCell { column, row: 0 }),
        })
        .collect();
    d.hosted.send(vec![Command::DeclareGroups(groups)]);
    d.open_at(1);
    let a = d.id(0);
    let held = d.on_tile(0, 132.0, 124.0);
    let off_the_tiles = (900.0, 400.0);
    let output = d.hosted.fixture.output_ids()[0];
    let open = (d.hosted.fixture.state().open_declared(output)).expect("open");
    let draws = open.frame.as_ref().expect("a frame").draws();
    assert!(
        (draws.iter()).all(|n| {
            n.drawn_at(Point::new(off_the_tiles.0, off_the_tiles.1))
                .is_none()
        }),
        "a point off the tiles"
    );
    d.drag(held, off_the_tiles);
    assert_eq!(d.group(0), Some(GroupId(1)));
    assert_eq!(d.changes(), []);
    let scene = d.scene(16);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(d.windows_of(&nodes[0]), [a], "flying back");
    let p = nodes[0].map.map(Point::new(132.0, 124.0)).expect("drawn");
    assert!(
        (p.x() - off_the_tiles.0).hypot(p.y() - off_the_tiles.1) < 0.5 * (off_the_tiles.0 - held.0),
        "near where it was let go: {p:?}"
    );
    assert_eq!(d.windows_of(d.tile(nodes, 1, 1)), []);
    drop(scene);
    let scene = d.scene(3000);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(d.windows_of(d.tile(nodes, 0, 1)), [a], "back in its tile");
    assert_eq!(d.origin(0), (100.0, 100.0));
}

/// J-8449 (what moves is the flights): a key's send flies its window from its tile to its new
/// one; a device loss in the flight ends the mode at once (`End::Rebuilt`) and the send stays.
#[test]
fn a_key_s_send_flies_and_a_device_loss_in_its_flight_keeps_the_send() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![still_expo()]);
    d.open_at(1);
    let a = d.id(0);
    let over = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(over.0, over.1);
    d.fixture().key_combo(&[KEY_F1]);
    assert_eq!(d.group(0), Some(GroupId(3)), "F1: the third cell");
    let scene = d.scene(16);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(d.windows_of(&nodes[0]), [a], "flying");
    assert_eq!(nodes.len(), 5);
    drop(scene);
    assert!(d.needs_frame());
    d.fixture().state_mut().effects_device_lost();
    assert_eq!(d.phase(), Phase::Inactive, "the mode ends");
    assert_eq!(d.group(0), Some(GroupId(3)), "the send stays");
    assert!(d.scene(17).declared.is_none());
    assert!(!d.needs_frame());
}

// J-6790 over a held press: a Custom action a declared key starts while the press is held.

/// `still_expo` with Down a Custom action.
fn still_expo_with_a_custom_down() -> DeclareOverview {
    let mut expo = still_expo();
    expo.body
        .as_mut()
        .expect("a body")
        .inputs
        .push(OverviewInput {
            on: OverviewTrigger::Key("Down".into()),
            action: Some(OverviewAction::Custom(9)),
        });
    expo
}

impl Desk {
    /// The Custom actions the host was told of since, and nothing else.
    fn customs(&mut self) -> Vec<OverviewCustom> {
        (self.hosted.host.pending().into_iter())
            .filter_map(|msg| match msg {
                ToPolicy::Event(Event::OverviewCustom(custom)) => Some(custom),
                _ => None,
            })
            .collect()
    }

    /// The host answers a Custom action.
    fn answer(&mut self, custom: &OverviewCustom, kind: OverviewCommandKind) {
        self.hosted.send(vec![Command::Overview(OverviewCommand {
            mode: custom.mode,
            kind,
            instance: custom.instance,
            request: custom.request,
        })]);
    }

    /// The pointer presses the first window in its tile, and Down starts the Custom action
    /// while the press holds: the action, once.
    fn press_then_custom(&mut self) -> OverviewCustom {
        self.hosted.host.pending();
        let held = self.on_tile(0, 132.0, 124.0);
        self.fixture().pointer_at(held.0, held.1);
        self.fixture().button(BTN_LEFT, true);
        self.fixture().key_combo(&[KEY_DOWN]);
        let customs = self.customs();
        let [custom] = customs[..] else {
            panic!("one Custom action: {customs:?}");
        };
        custom
    }
}

/// J-6790 (the drag's release ends with no choice while a Custom action waits), over a held
/// press: a press that does not lift clicks nothing at its release while a Custom action a key
/// started during the press waits; the answer then applies.
#[test]
fn a_held_press_released_while_a_custom_action_waits_clicks_nothing() {
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1)],
        vec![still_expo_with_a_custom_down()],
    );
    let _pin = Pin::at(MonotonicClock.now());
    d.open();
    let custom = d.press_then_custom();
    d.fixture().button(BTN_LEFT, false);
    assert_eq!(d.requests(), [], "no click at the release");
    assert_eq!(d.choice(), Some(0));
    assert_eq!(d.phase(), Phase::Active);
    d.answer(&custom, OverviewCommandKind::Close);
    assert!(
        matches!(d.phase(), Phase::Closing(_) | Phase::Inactive),
        "the answer applies (its motion at once): {:?}",
        d.phase()
    );
}

/// J-6790 over a held press: a window lifted while a Custom action waits and let go on another
/// tile is not sent; it flies back to its own tile, and the answer then applies.
#[test]
fn a_lift_let_go_while_a_custom_action_waits_sends_nothing_and_flies_back() {
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1)],
        vec![still_expo_with_a_custom_down()],
    );
    let _pin = Pin::at(MonotonicClock.now());
    d.open_at(1);
    let a = d.id(0);
    let custom = d.press_then_custom();
    let to = d.on_tile(2, 1270.0, 790.0);
    d.fixture().pointer_at(to.0, to.1);
    d.fixture().button(BTN_LEFT, false);
    assert_eq!(d.group(0), Some(GroupId(1)), "not sent");
    assert_eq!(d.origin(0), (100.0, 100.0));
    assert_eq!(d.sends(), (0, 0));
    assert_eq!(d.changes(), []);
    let scene = d.scene(16);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(d.windows_of(&nodes[0]), [a], "flying back");
    drop(scene);
    let scene = d.scene(3000);
    let nodes = &scene.declared.as_ref().expect("the expo").nodes;
    assert_eq!(d.windows_of(d.tile(nodes, 0, 1)), [a], "back in its tile");
    drop(scene);
    assert_eq!(d.phase(), Phase::Active);
    d.answer(&custom, OverviewCommandKind::Close);
    assert!(
        matches!(d.phase(), Phase::Closing(_) | Phase::Inactive),
        "the answer applies (its motion at once): {:?}",
        d.phase()
    );
}

/// M8's live cursor (W-C) over a lift (CP-M8-2's merge): a press on a window's tile presses a
/// live cursor, which stays pressed while the window is carried (a lift sets no shape of
/// kokeWM's own); the drop sends the window and lets the cursor go (its rest picture kept)
/// while the window flies to its tile.
#[test]
fn a_live_cursor_is_pressed_through_a_lift_and_let_go_at_its_drop() {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![still_expo()]);
    d.hosted.send(vec![ring(true)]);
    d.open_at(1);
    let output = d.hosted.fixture.output_ids()[0];
    let alpha = |d: &mut Desk, ms| {
        let drawn = d.scene(ms).cursor_decoration.expect("the live cursor");
        drawn.picture.pixels[3]
    };
    assert_eq!(alpha(&mut d, 2), 255, "at rest");
    let held = d.on_tile(0, 132.0, 124.0);
    let to = d.on_tile(2, 1270.0, 790.0);
    d.fixture().pointer_at(held.0, held.1);
    d.fixture().button(BTN_LEFT, true);
    assert_eq!(alpha(&mut d, 4), 255, "a frame behind");
    assert_eq!(alpha(&mut d, 6), 128, "pressed on the tile");
    d.fixture().pointer_at(to.0, to.1);
    assert_eq!(alpha(&mut d, 8), 128, "pressed while the window is carried");
    d.fixture().button(BTN_LEFT, false);
    assert_eq!(d.group(0), Some(GroupId(3)), "sent");
    assert_eq!(d.sends(), (1, 0));
    assert_eq!(alpha(&mut d, 16), 255, "let go at the drop");
    assert!(d.needs_frame(), "the window flies");
    let _scene = d.scene(3000);
    assert!(!d.needs_frame(), "landed");
    assert!(!d.hosted.fixture.state().cursor_animating(output));
}

// The M8 R findings on the sends (C1-1, C1-2, C1-3, C4-2, C4-5, C4-6, C4-7).

/// The host's world as the messages since make it, from `focus` (the focus it held), up to
/// the `WindowChanged` of window `of`: the focus it holds then.
fn focus_told_at_the_change(
    messages: Vec<ToPolicy>,
    mut focus: Option<koke_policy::contract::PolicyWindowId>,
    of: WindowId,
) -> Option<koke_policy::contract::PolicyWindowId> {
    for msg in messages {
        match msg {
            ToPolicy::FullState(world) => focus = world.window_focus,
            ToPolicy::WorldDelta(delta) => focus = delta.window_focus.unwrap_or(focus),
            ToPolicy::Event(Event::WindowChanged { info, .. }) if info.id == policy_window(of) => {
                return focus;
            }
            _ => {}
        }
    }
    panic!("the host was told no change of the window");
}

/// M8 R C1-1 (J-8448's focus, told in order): a focused window sent into a workspace its output
/// does not show leaves the focus before the host is told of the send, so the world the host
/// holds at `WindowChanged{INTERACTIVE}` has the focus on the front shown window, never on the
/// window gone out of sight; a drop and a key's send alike.
#[test]
fn the_host_is_told_a_send_with_the_focus_already_moved() {
    let specs = [spec(700.0, 100.0, 1), spec(100.0, 100.0, 1)];
    for key in [false, true] {
        let mut d = Desk::new(1, 5, &specs, vec![expo(false)]);
        let (c, a) = (d.id(0), d.id(1));
        d.open();
        d.hosted.host.pending();
        let held = d.on_tile(0, 132.0, 124.0);
        if key {
            d.fixture().pointer_at(held.0, held.1);
            d.fixture().key_combo(&[KEY_F1]);
        } else {
            d.drag(held, d.on_tile(2, 600.0, 400.0));
        }
        assert_eq!(d.group(1), Some(GroupId(3)), "key {key}");
        assert_eq!(d.hosted.fixture.state().windows().focus(), Some(c));
        let told = focus_told_at_the_change(d.hosted.host.pending(), Some(policy_window(a)), a);
        assert_eq!(told, Some(policy_window(c)), "key {key}");
    }
}

/// M8 R C1-2, the user's Q1 (a) (an exception to J-8765's top left): a window wider than its
/// output dropped into another workspace of the same output keeps its place, and changes its
/// workspace alone, when its output's top left would put it on the output next to it (the one
/// it would overlap most: here as much, and a tie goes to the last); it stays on its output.
#[test]
fn a_window_wider_than_its_output_dropped_keeps_its_place_when_the_top_left_is_another_output_s() {
    let wide = Spec {
        rect: (-400.0, 100.0, 2700.0, 48.0),
        group: 1,
        parent: None,
    };
    let mut d = Desk::new(2, 5, &[wide], vec![expo(false)]);
    let [left, _] = d.hosted.fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    assert_eq!(
        d.hosted.fixture.state().windows().output_of(d.id(0)),
        Some(left)
    );
    d.open();
    let held = d.on_tile(0, 100.0, 124.0);
    d.drag(held, d.on_tile(2, 600.0, 400.0));
    assert_eq!(d.group(0), Some(GroupId(3)), "sent");
    assert!(near(d.origin(0), (-400.0, 100.0)), "{:?}", d.origin(0));
    assert_eq!(
        d.hosted.fixture.state().windows().output_of(d.id(0)),
        Some(left),
        "on its output still"
    );
    assert_eq!(d.sends(), (1, 0));
}

/// KO's expo whose tile's click sends the window under the pointer into the third cell (its
/// drop as `expo`'s).
fn click_sends_expo() -> DeclareOverview {
    let mut expo = expo(false);
    let body = expo.body.as_mut().expect("a body");
    let click = (body.inputs.iter_mut())
        .find(|input| input.on == OverviewTrigger::Click(0))
        .expect("the tile's click");
    click.action = Some(send_action(
        OverviewSendWindow::UnderPointer,
        OverviewSendTarget::Number(3),
        false,
    ));
    expo
}

/// M8 R C1-3 (m8-stage5-freeze 1.2, O1: a press holds its window and is judged no more): a click
/// that sends the window under the pointer, on a template that also drops, sends the window its
/// press held, though the release is on the window next to it (within the lift's distance);
/// a press on no window sends nothing, though it is let go on one.
#[test]
fn a_click_s_send_sends_the_window_its_press_held() {
    let specs = [spec(100.0, 100.0, 1), spec(164.0, 100.0, 1)];
    let mut d = Desk::new(1, 5, &specs, vec![click_sends_expo()]);
    d.open();
    let pressed = d.on_tile(0, 160.0, 124.0);
    let released = d.on_tile(0, 188.0, 124.0);
    assert!((released.0 - pressed.0).hypot(released.1 - pressed.1) < 8.0);
    d.drag(pressed, released);
    assert_eq!(
        (d.group(0), d.group(1)),
        (Some(GroupId(3)), Some(GroupId(1))),
        "the pressed window sent, not the one under the release"
    );
    assert_eq!(d.sends(), (1, 0));

    let mut d = Desk::new(1, 5, &specs, vec![click_sends_expo()]);
    d.open();
    let pressed = d.on_tile(0, 80.0, 124.0);
    let released = d.on_tile(0, 108.0, 124.0);
    assert!((released.0 - pressed.0).hypot(released.1 - pressed.1) < 8.0);
    d.drag(pressed, released);
    assert_eq!(
        (d.group(0), d.group(1)),
        (Some(GroupId(1)), Some(GroupId(1))),
        "a press on no window sends nothing"
    );
    assert_eq!(d.sends(), (0, 0));
}

/// M8 R C4-2 (J-8765's drop place kept): a window the policy placed at a new size, whose
/// client has not committed it yet, keeps the place a drop gives it: neither its commit of the
/// size nor the batch's deadline puts it back where the policy's place was; it takes the size.
#[test]
fn a_drop_s_place_outlasts_the_policy_s_place_held_for_a_new_size() {
    for committed in [true, false] {
        let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
        d.open();
        d.hosted.send(vec![Command::Place {
            id: policy_window(d.id(0)),
            rect: PolicyRect {
                x: 200.0,
                y: 150.0,
                width: 96.0,
                height: 64.0,
            },
            transition: None,
        }]);
        assert!(near(d.origin(0), (100.0, 100.0)), "held for the size");
        let held = d.on_tile(0, 132.0, 124.0);
        d.drag(held, d.on_tile(2, 600.0, 400.0));
        assert_eq!(d.group(0), Some(GroupId(3)));
        assert!(near(d.origin(0), (568.0, 376.0)), "{:?}", d.origin(0));
        if committed {
            let client = &mut d.client;
            d.hosted.fixture.roundtrip(client).expect("a roundtrip");
            let toplevel = d.windows[0].1;
            d.client
                .ack_configure_and_attach_shm(
                    toplevel,
                    ShmContents::Sparse {
                        width: 96,
                        height: 64,
                        stride: 96 * 4,
                    },
                )
                .expect("attached");
            let client = &mut d.client;
            d.hosted.fixture.roundtrip(client).expect("a roundtrip");
            let rect = (d.hosted.fixture.state().windows().rect(d.id(0))).expect("placed");
            assert_eq!((rect.width(), rect.height()), (96.0, 64.0), "the new size");
        } else {
            d.fixture().state_mut().apply_due_batches(later(1000));
        }
        assert!(
            near(d.origin(0), (568.0, 376.0)),
            "committed {committed}: {:?}",
            d.origin(0)
        );
    }
}

/// KO's expo with a WINDOWS_IN_PLACE node of each workspace in front of its tile (drawn the
/// same, hit first), which draws nothing of a workspace.
fn expo_with_windows_in_place() -> DeclareOverview {
    let mut expo = expo(false);
    let body = expo.body.as_mut().expect("a body");
    let tile = (body.nodes.iter())
        .find(|node| node.view == OverviewView::Group && node.for_each)
        .copied()
        .expect("the tile");
    body.nodes.push(OverviewNode {
        view: OverviewView::WindowsInPlace,
        panels: false,
        ..tile
    });
    expo
}

/// M8 R C4-5 (m8-stage5-freeze 1.2's `to_under_pointer`: a GROUP view's item): the window
/// under the pointer and the workspace a send goes to are found on the GROUP views alone, past
/// a WINDOWS_IN_PLACE node of the workspace in front: a key's send of the window under the
/// pointer sends it.
#[test]
fn a_send_finds_the_window_and_the_workspace_on_the_group_views_alone() {
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1)],
        vec![expo_with_windows_in_place()],
    );
    d.open();
    let over = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(over.0, over.1);
    d.fixture().key_combo(&[KEY_F1]);
    assert_eq!(d.group(0), Some(GroupId(3)), "sent");
    assert_eq!(d.sends(), (1, 0));
}

/// M8 R C4-6 (J-8449: a send is no transition, and leaves none of its windows to one): a
/// window sent while a switch of its output's workspace slides is no longer the slide's: sent
/// out of the workspace leaving into a hidden one through an expo opened and closed within the
/// slide, it is not drawn in the frames left of the slide, while the window coming in slides on
/// (frames apart by less than the simulation's longest step, `MAX_SIM_ADVANCE`).
#[test]
fn a_window_sent_during_a_slide_leaves_the_slide() {
    // The frames are apart by what they say, however long the test takes between them.
    let _clock = Pin::at(MonotonicClock.now());
    let mut d = Desk::new(
        1,
        5,
        &[spec(100.0, 100.0, 1), spec(400.0, 300.0, 2)],
        vec![still_expo()],
    );
    let (a, b) = (d.id(0), d.id(1));
    let output = d.hosted.fixture.output_ids()[0];
    d.hosted.send(vec![Command::ActivateGroup {
        output: PolicyOutputId(output.0),
        group: PolicyGroupId(2),
        transition: Some(koke_policy::contract::AnimationSpec {
            effect: koke_policy::contract::Effect::Slide,
            duration_ms: 2000,
            curve: None,
            params: None,
            user_effect: None,
        }),
    }]);
    let drawn = |d: &mut Desk, ms: u64| {
        let scene = d.scene(ms);
        let state = d.hosted.fixture.state();
        (scene.windows.iter())
            .filter_map(|w| {
                let id = (state.windows().iter()).map(|(id, _)| id).find(|&id| {
                    (state.windows().get(id)).is_some_and(|x| *x.window() == w.window)
                })?;
                Some((id, w.visual.as_ref().map(|v| v.drawn)))
            })
            .collect::<Vec<_>>()
    };
    let before = drawn(&mut d, 100);
    assert!(
        before
            .iter()
            .any(|&(id, visual)| id == a && visual.is_some()),
        "the window leaving slides out: {before:?}"
    );
    d.open_at(150);
    let over = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(over.0, over.1);
    d.fixture().key_combo(&[KEY_F1]);
    assert_eq!(d.group(0), Some(GroupId(3)), "sent");
    d.fixture().key_combo(&[KEY_ESC]);
    d.fixture().state_mut().overview_due(later(300));
    assert_eq!(d.phase(), Phase::Inactive);
    // Within the simulation's longest step from the expo's last frame (no jump to the ends).
    let after = drawn(&mut d, 300);
    assert!(
        after.iter().all(|&(id, _)| id != a),
        "the window sent into a hidden workspace is not drawn: {after:?}"
    );
    assert!(
        after
            .iter()
            .any(|&(id, visual)| id == b && visual.is_some()),
        "the window coming in slides on: {after:?}"
    );
}

/// M8 R C4-7 (J-3999: a taskbar's switch and an overview's are apart): a taskbar's request for
/// the workspace an expo's send with `follow` asked for, refused first, is no answer to the
/// expo's: the expo still waits for its own, closes on the workspace once it is let show, and
/// the window sent takes the focus back. The workspaces are the monitor's here, so that a
/// taskbar (kokectl's `workspace activate`) may activate them.
#[test]
fn a_taskbar_s_refusal_is_no_answer_to_an_overview_s_follow() {
    let specs = [spec(700.0, 100.0, 1), spec(100.0, 100.0, 1)];
    let mut d = Desk::new(1, 5, &specs, vec![expo(false)]);
    let a = d.id(1);
    let groups = (1..=4)
        .map(|n| GroupDecl {
            id: PolicyGroupId(n),
            name: format!("{n}"),
            output: Some(koke_policy::contract::HeadIdentity {
                make: String::new(),
                model: String::new(),
                serial: String::new(),
                connector: "fixture-1".into(),
            }),
            cell: Some(GridCell {
                column: n - 1,
                row: 0,
            }),
        })
        .collect();
    d.hosted.send(vec![Command::DeclareGroups(groups)]);
    assert_eq!(d.group(1), Some(GroupId(1)));
    d.open();
    d.hosted.host.pending();
    let over = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(over.0, over.1);
    d.fixture().key_combo(&[KEY_F4]);
    assert_eq!(d.group(1), Some(GroupId(3)));
    let followed = d.hosted.request();
    assert!(matches!(
        followed.kind,
        RequestKind::ActivateGroup {
            group: PolicyGroupId(3),
            mode: Some(MODE),
            ..
        }
    ));
    (d.fixture().state_mut())
        .kokectl_activate_workspace(GroupId(3))
        .expect("asked");
    let bar = d.hosted.request();
    assert!(matches!(
        bar.kind,
        RequestKind::ActivateGroup {
            group: PolicyGroupId(3),
            cause: koke_policy::contract::GroupSwitchCause::ExtWorkspace,
            ..
        }
    ));
    let verdict = |allow| {
        Reply::ActivateGroup(koke_policy::contract::ActivateGroupReply {
            allow,
            transition: None,
        })
    };
    d.hosted.answer(&bar, verdict(false));
    assert_eq!(
        d.phase(),
        Phase::Closing(crate::app::overview::Closing::Chosen),
        "the expo waits for its own answer"
    );
    d.hosted.answer(&followed, verdict(true));
    d.fixture().state_mut().overview_due(later(9000));
    assert_eq!(d.phase(), Phase::Inactive, "closed on it");
    let output = d.hosted.fixture.output_ids()[0];
    let state = d.hosted.fixture.state();
    assert_eq!(state.windows().shown_group(output), Some(GroupId(3)));
    assert_eq!(state.windows().focus(), Some(a), "back on the window sent");
}

/// How [`taken_only_once_landed`] takes the window under the pointer.
#[derive(Copy, Clone, Debug)]
enum Picks {
    /// A press lifts it, let go on the second tile: a drop into workspace 2.
    Press,
    /// F2: a key's send into the cell to the right, workspace 4.
    Key,
}

/// M8 R C4-4 (m8-plan 3.3, J-8442: a flying window is drawn in front, out of its tile): while a
/// window F1 sent flies to its new tile, its place in that tile is no window to take: `picks`
/// there takes the window the tile draws under it; once the flight landed (the frame drawn after
/// its end), it takes the window sent, in front.
fn taken_only_once_landed(picks: Picks) {
    for landed in [false, true] {
        let what = format!("{picks:?}, landed: {landed}");
        let specs = [spec(100.0, 100.0, 3), spec(100.0, 100.0, 1)];
        let mut d = Desk::new(1, 5, &specs, vec![still_expo()]);
        d.open_at(1);
        let (under, sent) = (d.id(0), d.id(1));
        let over = d.on_tile(0, 132.0, 124.0);
        d.fixture().pointer_at(over.0, over.1);
        d.fixture().key_combo(&[KEY_F1]);
        assert_eq!(d.group(1), Some(GroupId(3)), "{what}: F1 sent it");
        let scene = d.scene(if landed { 3000 } else { 16 });
        let nodes = &scene.declared.as_ref().expect("the expo").nodes;
        if landed {
            assert_eq!(
                d.windows_of(d.tile(nodes, 0, 3)),
                [sent, under],
                "{what}: in its tile, in front"
            );
        } else {
            assert_eq!(d.windows_of(&nodes[0]), [sent], "{what}: flying");
            assert_eq!(
                d.windows_of(d.tile(nodes, 1, 3)),
                [under],
                "{what}: the tile draws the other"
            );
        }
        drop(scene);
        let at = d.on_tile(2, 132.0, 124.0);
        let to = match picks {
            Picks::Press => {
                let to = d.on_tile(1, 600.0, 400.0);
                d.drag(at, to);
                GroupId(2)
            }
            Picks::Key => {
                d.fixture().pointer_at(at.0, at.1);
                d.fixture().key_combo(&[KEY_F2]);
                GroupId(4)
            }
        };
        let (taken, left) = if landed { (1, 0) } else { (0, 1) };
        assert_eq!(d.group(taken), Some(to), "{what}: the window taken");
        assert_eq!(d.group(left), Some(GroupId(3)), "{what}: the other stays");
    }
}

/// M8 R C4-4: [`taken_only_once_landed`] by a press.
#[test]
fn a_flying_window_is_pressed_nowhere_until_it_lands() {
    taken_only_once_landed(Picks::Press);
}

/// M8 R C4-4: [`taken_only_once_landed`] by a key's send of the window under the pointer.
#[test]
fn a_flying_window_is_sent_by_no_key_until_it_lands() {
    taken_only_once_landed(Picks::Key);
}

// The findings of W1's review (the Codex review of the M8 R fixes: W1C-1, W1C-2, W1C-3, W1C-7,
// W1C-8; the tests-docs review's M1 and M2).

impl Desk {
    /// The client of window `at` takes the size its last configure asked for.
    fn commit_configured(&mut self, at: usize) {
        let client = &mut self.client;
        self.hosted.fixture.roundtrip(client).expect("a roundtrip");
        let toplevel = self.windows[at].1;
        let (width, height) = (self.client.last_configure(toplevel))
            .expect("a configure")
            .size;
        self.client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::Sparse {
                    width,
                    height,
                    stride: width * 4,
                },
            )
            .expect("attached");
        let client = &mut self.client;
        self.hosted.fixture.roundtrip(client).expect("a roundtrip");
    }

    /// The host sets window `at`'s state.
    fn set_state(&mut self, at: usize, state: WindowState) {
        let id = policy_window(self.id(at));
        self.hosted.send(vec![Command::SetState {
            id,
            state,
            transition: None,
        }]);
    }

    /// The host places window `at` at (`x`, `y`) at a new size, `width` by 64: held until its
    /// client takes the size.
    fn place_at_a_new_size(&mut self, at: usize, (x, y): (f64, f64), width: f64) {
        let id = policy_window(self.id(at));
        self.hosted.send(vec![Command::Place {
            id,
            rect: PolicyRect {
                x,
                y,
                width,
                height: 64.0,
            },
            transition: None,
        }]);
    }
}

/// The desk of W1C-1's tests: a window (64x48 at (100, 100))
/// maximized under a top panel 100 high (so the drop's place differs from its maximized one),
/// then told to unmaximize, its client not answering yet, and dropped in its own tile where its
/// top left goes to the output's top left.
fn dropped_while_its_unmaximize_waits() -> Desk {
    let mut d = Desk::new(1, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
    let panel = (d.client)
        .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 100))
        .expect("a layer surface");
    let client = &mut d.client;
    d.hosted.fixture.roundtrip(client).expect("a roundtrip");
    d.client.ack_layer_and_attach(panel).expect("a drawn panel");
    let client = &mut d.client;
    d.hosted.fixture.roundtrip(client).expect("a roundtrip");
    d.set_state(0, WindowState::Maximized);
    d.commit_configured(0);
    let maximized = (d.hosted.fixture.state().windows().rect(d.id(0))).expect("placed");
    assert_eq!(
        (maximized.left(), maximized.top(), maximized.width()),
        (0.0, 100.0, 1280.0),
        "under the panel"
    );
    d.set_state(0, WindowState::Normal);
    d.open();
    d.drag(d.on_tile(0, 640.0, 400.0), d.on_tile(0, 640.0, 300.0));
    assert_eq!(d.group(0), Some(GroupId(1)));
    assert!(near(d.origin(0), (0.0, 0.0)), "{:?}", d.origin(0));
    d
}

/// The place window `at` of `d` goes back to from its mode, as (x, y, width, height).
fn restore_of(d: &Desk, at: usize) -> Option<(f64, f64, f64, f64)> {
    (d.hosted.fixture.state().windows().restore(d.id(at)))
        .map(|r| (r.left(), r.top(), r.width(), r.height()))
}

/// W1C-1 (C4-2's held places; CXM2-2's place to go back to): a window dropped while its
/// unmaximize waits for its client goes back from its next maximize to where the drop put it,
/// at its own size, once its client took the size.
#[test]
fn a_window_dropped_while_its_unmaximize_waits_goes_back_to_the_drop_from_its_next_maximize() {
    let mut d = dropped_while_its_unmaximize_waits();
    d.commit_configured(0);
    let rect = (d.hosted.fixture.state().windows().rect(d.id(0))).expect("placed");
    assert_eq!(
        (rect.left(), rect.top(), rect.width(), rect.height()),
        (0.0, 0.0, 64.0, 48.0),
        "at the drop, at its own size"
    );
    d.set_state(0, WindowState::Maximized);
    assert_eq!(restore_of(&d, 0), Some((0.0, 0.0, 64.0, 48.0)));
}

/// W1C-1: [`dropped_while_its_unmaximize_waits`]'s window maximized again before its client
/// took its own size: it goes back to the drop's place at that size.
#[test]
fn a_window_dropped_while_its_unmaximize_waits_and_maximized_again_goes_back_to_the_drop() {
    let mut d = dropped_while_its_unmaximize_waits();
    d.set_state(0, WindowState::Maximized);
    assert_eq!(restore_of(&d, 0), Some((0.0, 0.0, 64.0, 48.0)));
}

/// W1C-7 (C4-2's held places): a window the policy placed at a new size, dropped on another
/// tile where the drop puts it where it is (at the output's bottom right corner), keeps that
/// place once its client took the size (`committed`) or the batch's deadline passed.
fn a_drop_at_the_same_place_outlasts_the_policy_s_place(committed: bool) {
    let mut d = Desk::new(1, 5, &[spec(1216.0, 752.0, 1)], vec![expo(false)]);
    d.open();
    d.place_at_a_new_size(0, (200.0, 150.0), 96.0);
    d.drag(d.on_tile(0, 1248.0, 776.0), d.on_tile(2, 1279.0, 799.0));
    assert_eq!(d.group(0), Some(GroupId(3)), "sent");
    assert!(near(d.origin(0), (1216.0, 752.0)), "{:?}", d.origin(0));
    if committed {
        d.commit_configured(0);
    } else {
        d.fixture().state_mut().apply_due_batches(later(1000));
    }
    assert!(
        near(d.origin(0), (1216.0, 752.0)),
        "committed {committed}: {:?}",
        d.origin(0)
    );
}

/// W1C-7: [`a_drop_at_the_same_place_outlasts_the_policy_s_place`], the client taking the size.
#[test]
fn a_drop_at_the_same_place_outlasts_the_policy_s_place_at_the_commit() {
    a_drop_at_the_same_place_outlasts_the_policy_s_place(true);
}

/// W1C-7: [`a_drop_at_the_same_place_outlasts_the_policy_s_place`], the batch's deadline passing.
#[test]
fn a_drop_at_the_same_place_outlasts_the_policy_s_place_at_the_deadline() {
    a_drop_at_the_same_place_outlasts_the_policy_s_place(false);
}

/// W1C-2 (the user's Q1 (a) at the size a window is about to take): a window the policy placed
/// inside its output at a new size, dropped where its present size fits but the new one would
/// be the next output's, keeps its place and changes its workspace alone: once its client took
/// the size, it is where the policy put it, on its output.
#[test]
fn a_drop_whose_place_the_held_size_would_put_on_the_next_output_keeps_the_place() {
    let mut d = Desk::new(2, 5, &[spec(100.0, 100.0, 1)], vec![expo(false)]);
    let left = d.hosted.fixture.output_ids()[0];
    d.open();
    d.place_at_a_new_size(0, (200.0, 150.0), 300.0);
    d.drag(d.on_tile(0, 132.0, 124.0), d.on_tile(2, 1248.0, 400.0));
    assert_eq!(d.group(0), Some(GroupId(3)), "sent");
    assert!(near(d.origin(0), (100.0, 100.0)), "{:?}", d.origin(0));
    d.commit_configured(0);
    let state = d.hosted.fixture.state();
    assert_eq!(state.windows().output_of(d.id(0)), Some(left));
    assert!(near(d.origin(0), (200.0, 150.0)), "{:?}", d.origin(0));
}

/// [`expo_with_windows_in_place`] whose WINDOWS_IN_PLACE node, in front of the tile, sends the
/// window under the pointer into the third cell when clicked.
fn expo_whose_front_node_click_sends() -> DeclareOverview {
    let mut expo = expo_with_windows_in_place();
    let body = expo.body.as_mut().expect("a body");
    let front = u32::try_from(body.nodes.len() - 1).expect("a place");
    body.inputs.push(OverviewInput {
        on: OverviewTrigger::Click(front),
        action: Some(send_action(
            OverviewSendWindow::UnderPointer,
            OverviewSendTarget::Number(3),
            false,
        )),
    });
    expo
}

/// W1C-3 (m8-stage5-freeze 1.2's `window.under_pointer`: on the GROUP views): a click on a node
/// in front of the tiles that sends the window under the pointer sends the window of the tile
/// under its press; a click on no window sends nothing.
#[test]
fn a_click_s_send_finds_the_window_under_its_press_on_the_group_views() {
    let specs = [spec(100.0, 100.0, 1)];
    let mut d = Desk::new(1, 5, &specs, vec![expo_whose_front_node_click_sends()]);
    d.open();
    let on = d.on_tile(0, 132.0, 124.0);
    d.drag(on, on);
    assert_eq!(
        d.group(0),
        Some(GroupId(3)),
        "the window under the press sent"
    );
    assert_eq!(d.sends(), (1, 0));

    let mut d = Desk::new(1, 5, &specs, vec![expo_whose_front_node_click_sends()]);
    d.open();
    let off = d.on_tile(0, 600.0, 600.0);
    d.drag(off, off);
    assert_eq!(
        d.group(0),
        Some(GroupId(1)),
        "a click on no window sends nothing"
    );
    assert_eq!(d.sends(), (0, 0));
}

/// The tests-docs review's M1 (C1-3's click, judged at the press): a tile whose click sends the
/// window under the pointer and that declares no drop sends the window under the press at once;
/// a click on no window sends nothing.
#[test]
fn a_click_s_send_on_a_tile_without_a_drop_sends_the_window_under_its_press() {
    let click_only = || {
        let mut expo = click_sends_expo();
        let body = expo.body.as_mut().expect("a body");
        body.inputs
            .retain(|input| !matches!(input.on, OverviewTrigger::Drop(_)));
        expo
    };
    let specs = [spec(100.0, 100.0, 1)];
    let mut d = Desk::new(1, 5, &specs, vec![click_only()]);
    d.open();
    let on = d.on_tile(0, 132.0, 124.0);
    d.fixture().pointer_at(on.0, on.1);
    d.fixture().button(BTN_LEFT, true);
    assert_eq!(d.group(0), Some(GroupId(3)), "sent at the press");
    d.fixture().button(BTN_LEFT, false);
    assert_eq!(d.sends(), (1, 0));

    let mut d = Desk::new(1, 5, &specs, vec![click_only()]);
    d.open();
    let off = d.on_tile(0, 600.0, 600.0);
    d.drag(off, off);
    assert_eq!(
        d.group(0),
        Some(GroupId(1)),
        "a click on no window sends nothing"
    );
    assert_eq!(d.sends(), (0, 0));
}

/// The tests-docs review's M2 (the user's Q1 (a) for a family, J-8450): a window wider than its
/// output, dropped where its place would be the next output's, keeps its place, and so does its
/// dialog; both change their workspace.
#[test]
fn a_wide_window_s_dialog_keeps_its_place_with_it() {
    let wide = Spec {
        rect: (-400.0, 100.0, 2700.0, 48.0),
        group: 1,
        parent: None,
    };
    let dialog = Spec {
        rect: (100.0, 300.0, 64.0, 48.0),
        group: 1,
        parent: Some(0),
    };
    let mut d = Desk::new(2, 5, &[wide, dialog], vec![expo(false)]);
    d.open();
    d.drag(d.on_tile(0, 100.0, 124.0), d.on_tile(2, 600.0, 400.0));
    assert_eq!(
        (d.group(0), d.group(1)),
        (Some(GroupId(3)), Some(GroupId(3)))
    );
    assert!(near(d.origin(0), (-400.0, 100.0)), "{:?}", d.origin(0));
    assert!(near(d.origin(1), (100.0, 300.0)), "{:?}", d.origin(1));
    assert_eq!(d.sends(), (1, 0));
}

/// W1C-8 (C4-4's flights: a window drawn flying is in no tile): the fifth flight lands the
/// first at once, but the frame drawn last drew that one flying: until the next frame, its
/// place in its new tile is no window to take, and a key's send there takes the window under it.
/// The clock is pinned, so that no flight lands on its own between the steps.
#[test]
fn a_flight_the_fifth_landed_is_taken_nowhere_until_the_next_frame() {
    let _pin = Pin::at(MonotonicClock.now());
    let specs = [
        spec(100.0, 100.0, 3),
        spec(100.0, 100.0, 1),
        spec(300.0, 100.0, 1),
        spec(500.0, 100.0, 1),
        spec(700.0, 100.0, 1),
        spec(900.0, 100.0, 1),
    ];
    let mut d = Desk::new(1, 5, &specs, vec![still_expo()]);
    d.open_at(1);
    for (at, x) in [(1, 132.0), (2, 332.0), (3, 532.0), (4, 732.0), (5, 932.0)] {
        let over = d.on_tile(0, x, 124.0);
        d.fixture().pointer_at(over.0, over.1);
        d.fixture().key_combo(&[KEY_F1]);
        assert_eq!(d.group(at), Some(GroupId(3)), "F1 sent window {at}");
        if at < 5 {
            let _scene = d.scene(16);
            let output = d.hosted.fixture.output_ids()[0];
            let open = (d.hosted.fixture.state().open_declared(output)).expect("open");
            assert!(
                open.carried.iter().any(|c| c.window == d.id(1)),
                "the first still flies"
            );
        }
    }
    let at = d.on_tile(2, 132.0, 124.0);
    d.fixture().pointer_at(at.0, at.1);
    d.fixture().key_combo(&[KEY_F2]);
    assert_eq!(d.group(0), Some(GroupId(4)), "the window under it taken");
    assert_eq!(d.group(1), Some(GroupId(3)), "the one drawn flying stays");
}

/// KO's sample's mode of windows that closes over its motion (mode 3, Alt+Tab) with F4 sending
/// the chosen window into the grid's second cell and following it there (M8 R2 F1-2).
fn windows_sending_and_following() -> DeclareOverview {
    let mut windows = mode(3);
    let body = windows.body.as_mut().expect("a body");
    body.inputs.push(OverviewInput {
        on: OverviewTrigger::Key("F4".into()),
        action: Some(send_action(
            OverviewSendWindow::Chosen,
            OverviewSendTarget::Number(2),
            true,
        )),
    });
    windows
}

/// M8 R2 F1-2: the mode of windows sends the focused window `a` into workspace 2 and follows it
/// (the focus to `c`, the source's front window, meanwhile), and A is typed before the policy
/// answers the switch: A waits for the answer. On the allow, the switch applies before the mode
/// gives the keyboard back: its first enter is `a`'s, and A follows there; on the refusal, it is
/// `c`'s, and A reaches `c` once. W8-R2#7: with `c` in no group (`grouped` false; the switch
/// leaves it shown), the allow enters `a` first all the same, and `c` gets no enter.
fn a_followed_send_holds_the_keys_until_the_answer(allow: bool, grouped: bool) {
    let specs = [spec(700.0, 100.0, 1), spec(100.0, 100.0, 1)];
    let mut d = Desk::new(1, 5, &specs, vec![windows_sending_and_following()]);
    let (c, a) = (d.id(0), d.id(1));
    let (tc, ta) = (d.windows[0].1, d.windows[1].1);
    if !grouped {
        d.hosted.send(vec![Command::SetGroup {
            id: policy_window(c),
            group: None,
        }]);
        let client = &mut d.client;
        d.hosted.fixture.roundtrip(client).expect("a roundtrip");
        d.hosted.host.pending();
        assert_eq!(d.group(0), None, "c in no group");
    }
    assert_eq!(d.hosted.fixture.state().windows().focus(), Some(a));
    let output = d.hosted.fixture.output_ids()[0];
    d.fixture().key(KEY_LEFTALT, true);
    d.fixture().key_combo(&[KEY_TAB]);
    assert_eq!(
        d.hosted.fixture.state().overview_shown(),
        Some((Mode::Declared(3), output))
    );
    let chosen =
        |d: &Desk| (d.hosted.fixture.state().open_declared(output)).and_then(|open| open.chosen());
    for _ in 0..2 {
        if chosen(&d) != Some(ItemId::Window(policy_window(a))) {
            d.fixture().key_combo(&[KEY_TAB]);
        }
    }
    assert_eq!(chosen(&d), Some(ItemId::Window(policy_window(a))));
    d.hosted.host.pending();
    d.fixture().key_combo(&[KEY_F4]);
    assert_eq!(d.group(1), Some(GroupId(2)), "a sent");
    assert_eq!(d.hosted.fixture.state().windows().focus(), Some(c));
    let request = d.hosted.request();
    assert!(
        matches!(
            request.kind,
            RequestKind::ActivateGroup {
                group: PolicyGroupId(2),
                ..
            }
        ),
        "{request:?}"
    );
    let client = &mut d.client;
    d.hosted.fixture.roundtrip(client).expect("a roundtrip");
    d.client.take_seat_events();
    d.fixture().key_combo(&[KEY_A]);
    let client = &mut d.client;
    d.hosted.fixture.roundtrip(client).expect("a roundtrip");
    let waiting = d.client.take_seat_events();
    assert!(
        !(waiting.iter()).any(|e| matches!(e, SeatEvent::Key { key: KEY_A, .. })),
        "A waits for the answer: {waiting:?}"
    );
    d.hosted.answer(
        &request,
        Reply::ActivateGroup(koke_policy::contract::ActivateGroupReply {
            allow,
            transition: None,
        }),
    );
    let client = &mut d.client;
    d.hosted.fixture.roundtrip(client).expect("a roundtrip");
    let events = d.client.take_seat_events();
    let first = (events.iter())
        .position(|e| matches!(e, SeatEvent::KeyboardEnter { .. }))
        .expect("an enter");
    let to = if allow { ta } else { tc };
    assert!(
        matches!(&events[first], SeatEvent::KeyboardEnter { surface, .. } if *surface == Some(to)),
        "the first enter: {events:?}"
    );
    let typed: Vec<(usize, bool)> = (events.iter().enumerate())
        .filter_map(|(at, e)| match *e {
            SeatEvent::Key {
                key: KEY_A,
                pressed,
            } => Some((at, pressed)),
            _ => None,
        })
        .collect();
    assert_eq!(
        typed.iter().map(|&(_, p)| p).collect::<Vec<_>>(),
        [true, false],
        "A once: {events:?}"
    );
    assert!(
        typed.iter().all(|&(at, _)| at > first),
        "A after the enter: {events:?}"
    );
    if allow {
        assert!(
            !(events.iter()).any(
                |e| matches!(e, SeatEvent::KeyboardEnter { surface, .. } if *surface == Some(tc))
            ),
            "no enter on c: {events:?}"
        );
    }
    let state = d.hosted.fixture.state();
    let shown = if allow { GroupId(2) } else { GroupId(1) };
    assert_eq!(state.windows().shown_group(output), Some(shown));
    assert_eq!(state.windows().focus(), Some(if allow { a } else { c }));
}

#[test]
fn a_followed_send_of_a_mode_of_windows_enters_the_window_sent_first_with_the_keys_after() {
    a_followed_send_holds_the_keys_until_the_answer(true, true);
}

#[test]
fn a_refused_follow_of_a_mode_of_windows_gives_the_keys_to_the_focus_left() {
    a_followed_send_holds_the_keys_until_the_answer(false, true);
}

#[test]
fn a_followed_send_enters_the_window_sent_before_a_groupless_one() {
    a_followed_send_holds_the_keys_until_the_answer(true, false);
}

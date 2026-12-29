// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the decorations as `State` drives them (m6-plan U5's wiring; J-4249), against the
//! headless fixture and a host of the third stage the test plays: a declared tree frames
//! a window with its insets from its first configure, the emergency frame is the UI path's,
//! a redeclaration of other insets configures the window once, a title role's press moves
//! the window, a close role closes it, a title change asks the host for its rebuild and the
//! answer ends the notice, the hover follows the pointer, and a published change moves on
//! the draw path; a shared window's Captured look (`captured`).

use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Rect, Size};
use koke_policy::contract::ui::{
    UiAnimation, UiContent, UiDecoration, UiFill, UiIcon, UiLength, UiNode, UiNodeId, UiRole,
    UiSlotKind, UiSpring, UiStyle,
};
use koke_policy::contract::{
    Answer, Command, DecorationMode as PolicyDecoration, Event, FromPolicy, ManageReply, Reply,
    RequestKind, ToPolicy, UiDeclare, UiPatch, UiSlotId, WindowState,
};

use crate::app::policy::bridge;
use crate::app::policy::remote::ConnectionId;
use crate::app::presentation::{FrameId, Redraw};
use crate::app::ui::test_support::{bar, rebuilt_bar};
use crate::testkit::client::{ClientToplevel, DecorationMode, ShmContents, TestClient};
use crate::testkit::fake_policy::FakePolicy;
use crate::testkit::fixture::Fixture;
use crate::testkit::input_codes::BTN_LEFT;
use crate::wm::WindowId;

/// The fixture with a host of the third stage connected that said `Hello` and read the
/// welcome.
struct Hosted {
    fixture: Fixture,
    host: FakePolicy,
    conn: ConnectionId,
}

impl Hosted {
    fn new() -> Self {
        Self::on(Fixture::new().expect("a fixture"))
    }

    /// [`new`](Self::new) on `fixture`.
    fn on(fixture: Fixture) -> Self {
        Self::speaking(fixture, 3)
    }

    /// [`on`](Self::on), a host of the contract's stage `version`.
    fn speaking(mut fixture: Fixture, version: u32) -> Self {
        let (ours, mut host) = FakePolicy::pair().expect("a socket pair");
        let conn = fixture.state_mut().connect_policy(ours).expect("connected");
        host.hello_in(version);
        assert!(fixture.state_mut().policy_readable(conn));
        let _welcome = host.pending();
        Self {
            fixture,
            host,
            conn,
        }
    }

    /// The host sends `commands`, and the loop reads them and runs.
    fn send(&mut self, commands: Vec<Command>) {
        self.host.send(FromPolicy::Commands(commands));
        assert!(self.fixture.state_mut().policy_readable(self.conn));
        self.fixture.settle(&mut []).expect("settled");
    }

    /// The host answers the next placement with (`x`, `y`), server-side decorated.
    fn place_next(&mut self, x: f64, y: f64) {
        let request = loop {
            match self.host.recv() {
                Some(ToPolicy::Request(request)) => break request,
                Some(_) => {}
                None => panic!("no request came"),
            }
        };
        assert!(matches!(request.kind, RequestKind::Manage { .. }));
        self.host.send(FromPolicy::Answer(Answer {
            seq: request.seq,
            reply: Reply::Manage(ManageReply {
                x,
                y,
                size: None,
                state: WindowState::Normal,
                focus: true,
                decoration: PolicyDecoration::Server,
                open: None,
                group: None,
                tiled: koke_policy::contract::TiledEdges::NONE,
            }),
            along: Vec::new(),
        }));
        assert!(self.fixture.state_mut().policy_readable(self.conn));
    }

    /// Maps a 64x48 SSD toplevel of `client` titled `title`, the host placing it at the
    /// origin.
    fn map_ssd(&mut self, client: &mut TestClient, title: &str) -> (ClientToplevel, WindowId) {
        self.map_ssd_at(client, title, (0.0, 0.0))
    }

    /// [`map_ssd`](Self::map_ssd), the host placing it at `at`.
    fn map_ssd_at(
        &mut self,
        client: &mut TestClient,
        title: &str,
        at: (f64, f64),
    ) -> (ClientToplevel, WindowId) {
        let toplevel = ssd_toplevel(client, title);
        self.fixture.roundtrip(client).expect("a roundtrip");
        self.place_next(at.0, at.1);
        self.fixture.roundtrip(client).expect("a roundtrip");
        client
            .ack_configure_and_attach_shm(toplevel, white(64, 48))
            .expect("mapped");
        self.fixture.settle(&mut [client]).expect("settled");
        (toplevel, only_window(&self.fixture))
    }

    /// The rebuild notices kokeWM sent the host since it last looked.
    fn notices(&mut self) -> Vec<koke_policy::contract::UiStateNotice> {
        self.host
            .pending()
            .into_iter()
            .filter_map(|msg| match msg {
                ToPolicy::Event(Event::UiState(notice)) => Some(notice),
                _ => None,
            })
            .collect()
    }
}

fn declare(slot: u32, revision: u32, decoration: UiDecoration) -> Command {
    Command::UiDeclare(Box::new(UiDeclare {
        slot: UiSlotId(slot),
        kind: Some(UiSlotKind::Decoration(decoration)),
        revision,
    }))
}

fn only_window(fixture: &Fixture) -> WindowId {
    let ids: Vec<WindowId> = fixture.state().windows().iter().map(|(id, _)| id).collect();
    let [id] = ids[..] else {
        panic!("one window: {ids:?}");
    };
    id
}

fn frame(fixture: &Fixture, id: WindowId) -> Rect<f64, GlobalLogical> {
    fixture.state().windows().rect(id).expect("placed")
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

fn white(width: i32, height: i32) -> ShmContents {
    ShmContents::White { width, height }
}

/// A toplevel of `client` that asks for server-side decorations, titled `title`, its
/// initial commit made.
fn ssd_toplevel(client: &mut TestClient, title: &str) -> ClientToplevel {
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.set_title(toplevel, title).expect("a title");
    client.commit(toplevel).expect("the initial commit");
    toplevel
}

/// An SSD window under a host that declared `decoration`.
fn hosted_window(decoration: UiDecoration) -> (Hosted, TestClient, ClientToplevel, WindowId) {
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, decoration)]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (toplevel, id) = hosted.map_ssd(&mut client, "t");
    (hosted, client, toplevel, id)
}

/// A tree a host declared frames its windows with its insets (here a 30 px bar and no
/// border) from the first configure, and its revision is the one the draw path draws.
#[test]
fn a_policy_decoration_frames_the_window_with_its_insets() {
    let (hosted, _client, _toplevel, id) = hosted_window(bar(30));
    let state = hosted.fixture.state();
    assert!(state.decoration_is_ui(id), "the policy's tree decorates it");
    assert_eq!(frame(&hosted.fixture, id), rect(0.0, 0.0, 64.0, 78.0));
    let drawn = state
        .decoration_drawn(id, koke_time::MonoTime::ORIGIN)
        .expect("drawn by the UI path");
    assert_eq!(drawn.revision.insets().top, 30);
}

#[test]
fn cutout_client_corners_hit_resize_edges_and_leave_popups_hittable() {
    use crate::app::focus::Hit;
    use crate::testkit::client::{PopupParent, PopupSpec};

    let mut decoration = bar(30);
    decoration.root.role = Some(UiRole::ResizeEdge);
    decoration.root.style.as_mut().unwrap().corner_radius = Some(7.0);
    let (mut hosted, mut client, top, id) = hosted_window(decoration);
    let fixture = &mut hosted.fixture;
    let origin = frame(fixture, id).origin();
    let corner = Point::new(origin.x() + 0.5, origin.y() + 77.5);
    let inside = Point::new(origin.x() + 9.0, origin.y() + 77.5);
    let root = fixture
        .state()
        .windows()
        .get(id)
        .unwrap()
        .window()
        .toplevel()
        .unwrap()
        .wl_surface()
        .clone();
    let child = client
        .create_subsurface(top, (0, 43))
        .expect("a subsurface");
    client.set_window_geometry(top, [0, 0, 64, 48]).unwrap();
    client
        .attach_subsurface_shm(child, white(70, 5))
        .expect("a buffer");
    client.commit(top).expect("applies the child");
    fixture.roundtrip(&mut client).expect("commits applied");
    assert!(matches!(
        fixture.state().hit(corner),
        Some(Hit::Decoration(window, crate::decor::Part::Edge(crate::decor::Edge::BottomLeft))) if window == id
    ));
    assert!(matches!(
        fixture.state().hit(inside),
        Some(Hit::Surface { target: crate::app::focus::FocusTarget::Window(window), .. }) if window == id
    ));
    let overflow = Point::new(origin.x() + 68.0, origin.y() + 77.5);
    assert!(!matches!(
        fixture.state().hit(overflow),
        Some(Hit::Surface { target: crate::app::focus::FocusTarget::Window(window), .. }) if window == id
    ));
    let popup = client
        .create_popup(PopupParent::Toplevel(top), PopupSpec::at((0, 45), (8, 8)))
        .expect("a popup");
    client.commit_popup(popup).expect("initial popup commit");
    fixture.roundtrip(&mut client).expect("popup configured");
    client
        .ack_popup_and_attach(popup, white(8, 8))
        .expect("mapped popup");
    fixture.roundtrip(&mut client).expect("popup goes live");
    let (popup, _) = smithay::desktop::PopupManager::popups_for_surface(&root)
        .next()
        .expect("a tracked popup");
    assert!(matches!(
        fixture.state().hit(corner),
        Some(Hit::Surface { target: crate::app::focus::FocusTarget::Window(window), surface, .. })
            if window == id && &surface == popup.wl_surface()
    ));
}

#[test]
fn a_turned_client_corner_uses_the_output_under_the_pointer_and_the_bar_hovers() {
    use crate::app::focus::Hit;
    use crate::decor::{Edge, Part};

    let mut decoration = bar(30);
    decoration.root.role = Some(UiRole::ResizeEdge);
    decoration.root.style.as_mut().unwrap().corner_radius = Some(7.0);
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, decoration)]);
    let mut client = hosted.fixture.connect().unwrap();
    let (_, id) = hosted.map_ssd_at(&mut client, "t", (1250.0, 100.0));
    let fixture = &mut hosted.fixture;
    let state = fixture.state_mut();
    state.fx_mut().set_rotation(id, std::f64::consts::PI);
    let window = state.windows().get(id).unwrap().window();

    // The bottom-right corner at rest is past the output's right edge (1280).
    let corner = Point::new(1250.5, 100.5);
    let inside = Point::new(1259.0, 100.5);
    assert!(state.client_cutout_at(id, window, corner));
    assert!(!state.client_cutout_at(id, window, inside));
    assert_eq!(
        state.hit(corner),
        Some(Hit::Decoration(id, Part::Edge(Edge::BottomRight)))
    );
    assert!(matches!(state.hit(inside), Some(Hit::Surface { .. })));

    fixture.pointer_at(1270.0, 168.0);
    fixture.settle(&mut [&mut client]).unwrap();
    assert!(
        fixture
            .state()
            .decoration_hovered(id)
            .contains(&koke_ui::NodeId(2))
    );
    fixture.pointer_at(1270.0, 110.0);
    fixture.settle(&mut [&mut client]).unwrap();
    assert!(fixture.state().decoration_hovered(id).is_empty());
}

#[test]
fn a_tilted_client_keeps_its_rounded_cutout_and_loses_input_edge_on() {
    use crate::app::focus::Hit;
    use crate::decor::{Edge, Part};
    use crate::fx::{Tilt, VisualState};

    let mut decoration = bar(30);
    decoration.root.role = Some(UiRole::ResizeEdge);
    decoration.root.style.as_mut().unwrap().corner_radius = Some(7.0);
    let (mut hosted, _client, _top, id) = hosted_window(decoration);
    let visual = VisualState {
        tilt: Tilt::default().rotated(0.95, 0.0),
        ..VisualState::identity(frame(&hosted.fixture, id))
    };
    let state = hosted.fixture.state_mut();
    state.fx_mut().set_tilt(id, visual.tilt);
    let map = visual.projection();
    let corner = map.map(Point::new(0.5, 77.5)).unwrap();
    let inside = map.map(Point::new(9.0, 77.5)).unwrap();
    assert_eq!(
        state.hit(corner),
        Some(Hit::Decoration(id, Part::Edge(Edge::BottomLeft)))
    );
    assert!(matches!(state.hit(inside), Some(Hit::Surface { .. })));

    let edge = Tilt::default().rotated(0.0, std::f64::consts::FRAC_PI_2);
    state.fx_mut().set_tilt(id, edge);
    let window = state.windows().get(id).unwrap().window();
    let center = Point::new(32.0, 39.0);
    assert!(state.client_cutout_at(id, window, center));
    assert!(state.hit(center).is_none());
}

#[test]
fn input_uses_the_client_radius_from_the_displayed_maximize_sample() {
    use crate::app::ui::paint::decorations::LatestPieces;
    use crate::elements::effect::Radii;
    use crate::elements::layer::{ClientClip, client_geometry};
    use crate::elements::scene::tree_origin_at;
    use koke_policy::contract::ui::{UiCase, UiMask};
    use std::rc::Rc;

    let mut decoration = bar(30);
    decoration.insets_cases.clear();
    decoration.root.children[0].present = None;
    decoration.root.style.as_mut().unwrap().corner_radius = Some(16.0);
    decoration.root.cases.push(UiCase {
        when: UiMask::of([1]),
        style: UiStyle {
            corner_radius: Some(0.0),
            ..UiStyle::default()
        },
    });
    decoration.root.animation = Some(UiAnimation::Spring(UiSpring {
        response: 5.0,
        damping_fraction: 1.0,
    }));
    let (mut hosted, mut client, top, id) = hosted_window(decoration);
    hosted.send(vec![Command::SetState {
        id: bridge::policy_window(id),
        state: WindowState::Maximized,
        transition: None,
    }]);
    hosted.fixture.settle(&mut [&mut client]).unwrap();
    let size = client.configures(top).last().unwrap().1.size;
    client
        .ack_configure_and_attach_shm(top, white(size.0, size.1))
        .unwrap();
    hosted.fixture.settle(&mut [&mut client]).unwrap();

    let output = hosted.fixture.output_id();
    let state = hosted.fixture.state_mut();
    let out = state.output_frame(output).unwrap();
    let window = state.windows().get(id).unwrap().window().clone();
    let loc = state.geometry_corner(&window, state.windows.shown_at(id).unwrap());
    let tree = tree_origin_at(&window, loc, &out).unwrap();
    let rect = client_geometry(&window, tree, out.scale()).unwrap();
    let t = koke_time::Clock::now(&state.clock);
    let drawn = state.decoration_drawn(id, t).unwrap();
    let sampled = drawn
        .revision
        .scene_with(drawn.motion.as_ref().expect("the radius is springing"));
    let radius = Radii::from_logical(sampled.client_radii(), out.scale());
    assert_eq!(drawn.revision.scene().client_radii(), [0.0; 4]);
    assert_ne!(radius, Radii::SQUARE);

    // The output submits its frame `frame`, which drew the client through `radii`: input takes
    // its clip.
    let remember = |state: &mut crate::app::State, radii, frame| {
        state.ui_paint.keep_latest(
            output,
            vec![(
                id,
                LatestPieces::new(
                    Rc::new(Vec::new()),
                    tree,
                    out.scale(),
                    rect,
                    window.geometry(),
                )
                .with_client_clip(Some(ClientClip { rect, radii })),
            )],
        );
        state.output_redrawn(output, Redraw::Submitted(FrameId(frame)));
    };
    let corner = out.physical_to_global(Point::new(rect.loc.x, rect.loc.y + rect.size.h - 1));
    let corner = Point::new(corner.x() + 0.5, corner.y() + 0.5);
    remember(state, radius, 1);
    assert!(state.client_cutout_at(id, &window, corner));
    state.ui_paint.client_fell_back_to_rectangle(id, output);
    state.output_redrawn(output, Redraw::Submitted(FrameId(2)));
    assert!(!state.client_cutout_at(id, &window, corner));
    let outside = out.physical_to_global(Point::new(rect.loc.x + 1, rect.loc.y - 1));
    assert!(state.client_cutout_at(id, &window, outside));
    remember(state, Radii::SQUARE, 3);
    assert!(!state.client_cutout_at(id, &window, corner));
    assert!(!state.client_cutout_at(id, &window, outside));
}

/// UB4-1's documented fallback: a rounded window of two surfaces whose frame had no layer for
/// its client (the pool refused it, or it is not drawn yet) is drawn cut square to its client
/// box (`elements::scene`), and `State::scene_layers_attached` tells its latest pieces so: once
/// the output submits that frame, the client takes a point in its box's corner (no corner cut
/// in input either). A frame that had the layer draws the corner cut, and input follows it.
#[test]
fn a_rounded_window_drawn_without_its_layer_takes_its_corners_square() {
    use crate::app::ui::paint::decorations::LatestPieces;
    use crate::elements::effect::Radii;
    use crate::elements::layer::{ClientClip, client_geometry};
    use crate::elements::scene::{SceneDecoration, SceneUi, SceneWindowLayer, tree_origin_at};
    use smithay::backend::renderer::element::Id;
    use smithay::utils::Rectangle;
    use std::rc::Rc;

    let mut decoration = bar(30);
    decoration.insets_cases.clear();
    decoration.root.children[0].present = None;
    decoration.root.style.as_mut().unwrap().corner_radius = Some(16.0);
    let (mut hosted, mut client, top, id) = hosted_window(decoration);
    let child = client.create_subsurface(top, (8, 8)).unwrap();
    client.attach_subsurface_shm(child, white(12, 12)).unwrap();
    client.commit(top).unwrap();
    hosted.fixture.settle(&mut [&mut client]).unwrap();

    let output = hosted.fixture.output_id();
    let state = hosted.fixture.state_mut();
    let out = state.output_frame(output).unwrap();
    let window = state.windows().get(id).unwrap().window().clone();
    let loc = state.geometry_corner(&window, state.windows.shown_at(id).unwrap());
    let tree = tree_origin_at(&window, loc, &out).unwrap();
    let rect = client_geometry(&window, tree, out.scale()).unwrap();
    let radii = state.ui_paint.client_radii(id, out.scale(), None);
    assert_ne!(radii, Radii::SQUARE, "its client's corners are rounded");
    let corner = out.physical_to_global(Point::new(rect.loc.x, rect.loc.y + rect.size.h - 1));
    let corner = Point::new(corner.x() + 0.5, corner.y() + 0.5);

    // The output's frame `frame` drew the window through its rounded clip, its client from its
    // layer or not (`layer`); then it submits the frame.
    let drawn = |state: &mut crate::app::State, layer: Option<SceneWindowLayer>, frame| {
        state.ui_paint.keep_latest(
            output,
            vec![(
                id,
                LatestPieces::new(
                    Rc::new(Vec::new()),
                    tree,
                    out.scale(),
                    rect,
                    window.geometry(),
                )
                .with_client_clip(Some(ClientClip { rect, radii })),
            )],
        );
        let now = koke_time::Clock::now(&state.clock);
        let mut scene = state.scene_at(output, now);
        let w = (scene.windows.iter_mut())
            .find(|w| w.window == window)
            .expect("the window in the scene");
        w.decoration = Some(SceneDecoration {
            ui: SceneUi {
                client_radii: radii,
                ..SceneUi::of(id)
            },
        });
        w.layer = layer;
        let colors = crate::app::color::planned_colors();
        assert!(w.needs_client_layer(out.scale(), &colors.window(&window)));
        state.scene_layers_attached(output, &scene);
        state.output_redrawn(output, Redraw::Submitted(FrameId(frame)));
    };
    drawn(state, None, 1);
    assert!(
        !state.client_cutout_at(id, &window, corner),
        "drawn square without its layer, the corner is the client's"
    );
    let layer = SceneWindowLayer {
        id: Id::new(),
        texture: Rc::new(()),
        rect: Rectangle::from_size(rect.size),
        scale: out.scale(),
        revision: 1,
    };
    drawn(state, Some(layer), 2);
    assert!(
        state.client_cutout_at(id, &window, corner),
        "drawn from its layer, the corner is cut"
    );
}

/// J-12055's known edge (W9's E1): a ghost of a rounded window's surfaces alone (not dressed
/// in its decoration) shows its client through the corners the output's latest frame drew it
/// through: square once that frame fell back to the client's rectangle (UB4-1's fallback),
/// the frame's own radii otherwise; the draw path's radius now where the latest frame did not
/// draw the window, or drew it at another scale.
#[test]
fn an_undressed_ghost_takes_its_clients_corners_from_the_latest_frame() {
    use crate::app::ui::paint::decorations::LatestPieces;
    use crate::elements::effect::Radii;
    use crate::elements::layer::{ClientClip, client_geometry};
    use crate::elements::scene::tree_origin_at;
    use koke_geom::Scale120;
    use std::rc::Rc;

    let mut decoration = bar(30);
    decoration.insets_cases.clear();
    decoration.root.children[0].present = None;
    decoration.root.style.as_mut().unwrap().corner_radius = Some(16.0);
    let (mut hosted, _client, _top, id) = hosted_window(decoration);
    let output = hosted.fixture.output_id();
    let state = hosted.fixture.state_mut();
    let out = state.output_frame(output).unwrap();
    let window = state.windows().get(id).unwrap().window().clone();
    let loc = state.geometry_corner(&window, state.windows.shown_at(id).unwrap());
    let tree = tree_origin_at(&window, loc, &out).unwrap();
    let rect = client_geometry(&window, tree, out.scale()).unwrap();
    let now = state.ui_paint.client_radii(id, out.scale(), None);
    assert_ne!(
        now,
        Radii::SQUARE,
        "the premise: its client's corners are rounded"
    );
    let drawn = Radii([0.0, 0.0, 9.0, 9.0]);
    assert_ne!(drawn, now);
    // The output's latest frame drew the window at `scale`, its client through `radii`.
    let kept = |state: &mut crate::app::State, scale: Scale120, radii: Radii| {
        state.ui_paint.keep_latest(
            output,
            vec![(
                id,
                LatestPieces::new(Rc::new(Vec::new()), tree, scale, rect, window.geometry())
                    .with_client_clip(Some(ClientClip { rect, radii })),
            )],
        );
    };

    kept(state, out.scale(), drawn);
    state.ui_paint.client_fell_back_to_rectangle(id, output);
    assert_eq!(
        state.undressed_ghost_radii(id, output, out.scale()),
        Radii::SQUARE,
        "the latest frame drew its client square"
    );
    kept(state, out.scale(), drawn);
    assert_eq!(
        state.undressed_ghost_radii(id, output, out.scale()),
        drawn,
        "the latest frame's corners"
    );
    let other = Scale120::from_wire(180).unwrap();
    assert_ne!(other, out.scale());
    kept(state, other, drawn);
    assert_eq!(
        state.undressed_ghost_radii(id, output, out.scale()),
        now,
        "the latest frame was of another scale: the draw path's now"
    );
    state.ui_paint.keep_latest(output, Vec::new());
    assert_eq!(
        state.undressed_ghost_radii(id, output, out.scale()),
        now,
        "the latest frame did not draw it: the draw path's now"
    );
}

/// UB4-4 (a): while a maximized window's corner radius springs back to 0, its frames draw
/// the client's corner cut although the target's client area is square there: the point is
/// the decoration's (its frame's resize band, as at a cut-out corner), never the window behind.
#[test]
fn a_corner_cut_while_its_radius_springs_hits_the_decoration() {
    use crate::app::focus::Hit;
    use crate::app::ui::paint::decorations::LatestPieces;
    use crate::decor::{Edge, Part};
    use crate::elements::effect::Radii;
    use crate::elements::layer::{ClientClip, client_geometry};
    use crate::elements::scene::tree_origin_at;
    use koke_policy::contract::ui::{UiCase, UiMask};
    use std::rc::Rc;

    let mut decoration = bar(30);
    decoration.insets_cases.clear();
    decoration.root.children[0].present = None;
    decoration.root.role = Some(UiRole::ResizeEdge);
    decoration.root.style.as_mut().unwrap().corner_radius = Some(16.0);
    decoration.root.cases.push(UiCase {
        when: UiMask::of([1]),
        style: UiStyle {
            corner_radius: Some(0.0),
            ..UiStyle::default()
        },
    });
    decoration.root.animation = Some(UiAnimation::Spring(UiSpring {
        response: 5.0,
        damping_fraction: 1.0,
    }));
    let (mut hosted, mut client, top, id) = hosted_window(decoration);
    hosted.send(vec![Command::SetState {
        id: bridge::policy_window(id),
        state: WindowState::Maximized,
        transition: None,
    }]);
    hosted.fixture.settle(&mut [&mut client]).unwrap();
    let size = client.configures(top).last().unwrap().1.size;
    client
        .ack_configure_and_attach_shm(top, white(size.0, size.1))
        .unwrap();
    hosted.fixture.settle(&mut [&mut client]).unwrap();

    let output = hosted.fixture.output_id();
    let state = hosted.fixture.state_mut();
    let out = state.output_frame(output).unwrap();
    let window = state.windows().get(id).unwrap().window().clone();
    let loc = state.geometry_corner(&window, state.windows.shown_at(id).unwrap());
    let tree = tree_origin_at(&window, loc, &out).unwrap();
    let rect = client_geometry(&window, tree, out.scale()).unwrap();
    let t = koke_time::Clock::now(&state.clock);
    let drawn = state.decoration_drawn(id, t).unwrap();
    let sampled = drawn
        .revision
        .scene_with(drawn.motion.as_ref().expect("the radius is springing"));
    let radius = Radii::from_logical(sampled.client_radii(), out.scale());
    assert_eq!(drawn.revision.scene().client_radii(), [0.0; 4]);
    assert_ne!(radius, Radii::SQUARE);
    state.ui_paint.keep_latest(
        output,
        vec![(
            id,
            LatestPieces::new(
                Rc::new(Vec::new()),
                tree,
                out.scale(),
                rect,
                window.geometry(),
            )
            .with_client_clip(Some(ClientClip {
                rect,
                radii: radius,
            })),
        )],
    );
    state.output_redrawn(output, Redraw::Submitted(FrameId(1)));
    let corner = out.physical_to_global(Point::new(rect.loc.x, rect.loc.y + rect.size.h - 1));
    let corner = Point::new(corner.x() + 0.5, corner.y() + 0.5);
    assert!(state.client_cutout_at(id, &window, corner));
    let hit = state.hit(corner);
    assert!(
        matches!(
            hit,
            Some(Hit::Decoration(w, Part::Edge(Edge::BottomLeft))) if w == id
        ),
        "the decoration's resize band: {hit:?}"
    );
}

/// UB4-4 (b): a frame that draws a client's corner cut under a pointer that does not move (its
/// radius springing from 0, or from a radius too small to cut the corner's pixel: W7F-C-2)
/// gives the pointer to what is under it now once the output submits it, the decoration: the
/// client loses it, and a press there reaches the decoration alone, which starts its resize
/// (W7F-C-1).
#[test]
fn a_corner_a_frame_cuts_under_a_still_pointer_takes_it_from_the_client() {
    use crate::elements::effect::Radii;

    for first in [Radii::SQUARE, Radii([0.0, 0.0, 1.0, 1.0])] {
        a_corner_cut_from(first);
    }
}

/// [`a_corner_a_frame_cuts_under_a_still_pointer_takes_it_from_the_client`] from a frame of
/// `first`.
fn a_corner_cut_from(first: crate::elements::effect::Radii) {
    use crate::app::ui::paint::decorations::LatestPieces;
    use crate::elements::effect::Radii;
    use crate::elements::layer::{ClientClip, client_geometry};
    use crate::elements::scene::tree_origin_at;
    use crate::testkit::client::{ClientSurface, SeatEvent};
    use std::rc::Rc;

    let mut decoration = bar(30);
    decoration.root.role = Some(UiRole::ResizeEdge);
    decoration.root.style.as_mut().unwrap().corner_radius = Some(16.0);
    let (mut hosted, mut client, top, id) = hosted_window(decoration);
    let fixture = &mut hosted.fixture;
    let output = fixture.output_id();
    let state = fixture.state();
    let out = state.output_frame(output).unwrap();
    let window = state.windows().get(id).unwrap().window().clone();
    let loc = state.geometry_corner(&window, state.windows.shown_at(id).unwrap());
    let tree = tree_origin_at(&window, loc, &out).unwrap();
    let rect = client_geometry(&window, tree, out.scale()).unwrap();
    // A frame of the output that draws the client clipped to `radii`, as the runtime makes it:
    // its pieces kept, its layers attached, then the frame submitted.
    let mut frames = 0;
    let mut draw = |state: &mut crate::app::State, radii: Radii| {
        let kept = LatestPieces::new(
            Rc::new(Vec::new()),
            tree,
            out.scale(),
            rect,
            window.geometry(),
        )
        .with_client_clip(Some(ClientClip { rect, radii }));
        state.ui_paint.keep_latest(output, vec![(id, kept)]);
        let now = koke_time::Clock::now(&state.clock);
        let scene = state.scene_at(output, now);
        state.scene_layers_attached(output, &scene);
        frames += 1;
        state.output_redrawn(output, Redraw::Submitted(FrameId(frames)));
    };
    draw(fixture.state_mut(), first);
    let corner = out.physical_to_global(Point::new(rect.loc.x, rect.loc.y + rect.size.h - 1));
    fixture.pointer_at(corner.x() + 0.5, corner.y() + 0.5);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert!(
        matches!(client.pointer_focus(), Some(ClientSurface::Toplevel(t)) if t == top),
        "from {first:?}: on the client while its corner's pixel is drawn: {:?}",
        client.pointer_focus()
    );

    draw(fixture.state_mut(), Radii([0.0, 0.0, 16.0, 16.0]));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let focus = client.pointer_focus();
    client.take_seat_events();
    fixture.button(BTN_LEFT, true);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let pressed = client
        .seat_events()
        .iter()
        .any(|e| matches!(e, SeatEvent::Button { .. }));
    assert!(
        focus.is_none() && !pressed,
        "from {first:?}: the client keeps the pointer ({focus:?}) or hears the press ({pressed})"
    );
    assert!(
        client.is_resizing(top) && client.pointer_focus().is_none(),
        "from {first:?}: the decoration's band takes the press and resizes ({}), the client \
         stays without the pointer ({:?})",
        client.is_resizing(top),
        client.pointer_focus()
    );
    fixture.button(BTN_LEFT, false);
}

/// UB4-5: a pointer confined to a rounded window stays out of its cut corners (each corner's
/// square, its radius on a side): it never reaches the decoration there, whose leave would end
/// the confinement.
#[test]
fn a_pointer_confined_to_a_rounded_window_stays_out_of_its_cut_corners() {
    use crate::testkit::client::{ConstraintEvent, ConstraintLifetime, SeatEvent};

    let mut decoration = bar(30);
    decoration.root.role = Some(UiRole::ResizeEdge);
    decoration.root.style.as_mut().unwrap().corner_radius = Some(16.0);
    let (mut hosted, mut client, top, id) = hosted_window(decoration);
    let fixture = &mut hosted.fixture;
    let origin = frame(fixture, id).origin();
    let (x, y) = (origin.x(), origin.y());
    fixture.pointer_at(x + 20.0, y + 60.0);
    let confine = client
        .confine_pointer(top, None, ConstraintLifetime::Persistent)
        .expect("a confinement");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.pointer_by(1.0, 1.0);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined]
    );
    client.take_seat_events();

    // Towards the bottom-left corner, past its arc: its square is x 0..16, y 62..78 of the
    // frame (the client's lower corners take the frame's radius of 16).
    fixture.pointer_by(-20.0, 16.5);
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let at = fixture.state().pointer_location();
    let (px, py) = (at.x() - x, at.y() - y);
    let left = client
        .seat_events()
        .iter()
        .any(|e| matches!(e, SeatEvent::PointerLeave { .. }));
    assert!(
        !(px < 16.0 && py >= 62.0) && !left,
        "out of the corner's square ({px}, {py}), never left ({left}): {:?}",
        client.constraint_events(confine)
    );
    assert_eq!(
        client.constraint_events(confine),
        [ConstraintEvent::Confined],
        "still confined"
    );
}

/// With no tree for it (no host), a window's decoration is the emergency frame (m6-plan 4.5,
/// U6): laid out from `app::ui::emergency`'s tree with its insets (top 28, the other sides 3),
/// drawn and hit by the UI path; the pointer on its close button lights the button, and the
/// frame goes from the draw path with its window.
#[test]
fn without_a_tree_the_ui_path_draws_the_emergency_frame() {
    use crate::app::ui::emergency::{INSETS, nodes};
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = ssd_toplevel(&mut client, "t");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, white(64, 48))
        .expect("mapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    let id = only_window(&fixture);
    let state = fixture.state();
    assert!(state.decoration_is_ui(id), "the UI path's, not a theme's");
    assert_eq!(frame(&fixture, id), rect(0.0, 0.0, 70.0, 79.0));
    let revision = state.decoration_revision(id).expect("laid out");
    assert!(
        std::ptr::eq(revision.tree(), &*crate::app::ui::emergency::tree()),
        "the emergency frame's tree"
    );
    assert_eq!(revision.insets(), INSETS);
    assert_eq!(state.ui_paint.insets(id), Some(INSETS), "on the draw path");
    let record = state.windows.get(id).expect("the window");
    assert!(state.scene_decoration(id, record.window()).is_some());

    let close = revision.layout().get(nodes::CLOSE).expect("laid out").frame;
    let disc = |fixture: &Fixture| {
        let revision = fixture.state().decoration_revision(id).expect("laid out");
        revision.scene().items().iter().find_map(|item| {
            match (
                &item.paint,
                item.node == nodes::CLOSE && item.part == koke_ui::Part::Fill,
            ) {
                (koke_ui::Paint::Fill(koke_ui::Fill::Solid(color)), true) => Some(*color),
                _ => None,
            }
        })
    };
    assert_eq!(disc(&fixture), Some(koke_ui::Color(0x9999_A15C)));
    fixture.pointer_at(
        close.left() + close.width() / 2.0,
        close.top() + close.height() / 2.0,
    );
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        disc(&fixture),
        Some(koke_ui::Color(0xBBBB_C27A)),
        "hovered: lighter"
    );

    client.unmap(toplevel).expect("unmapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(fixture.state().ui_paint.insets(id), None, "let go");
}

/// A redeclaration of other insets asks for one configure of the window (its frame inside
/// the new insets); its commit publishes the revision and the frame together.
#[test]
fn a_redeclaration_of_other_insets_configures_the_window_once() {
    let (mut hosted, mut client, toplevel, id) = hosted_window(bar(30));
    let before = client.configures(toplevel).len();
    hosted.send(vec![declare(1, 2, bar(40))]);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let configures = client.configures(toplevel);
    assert_eq!(
        configures.len(),
        before + 1,
        "one configure: {configures:?}"
    );
    let (_, last) = configures.last().expect("a configure");
    assert_eq!(last.size, (64, 38), "the frame's 78 inside 40 above");
    assert_eq!(
        hosted
            .fixture
            .state()
            .decoration_shown_insets(id)
            .map(|i| i.top),
        Some(30.0),
        "the revision waits for the commit"
    );
    client
        .ack_configure_and_attach_shm(toplevel, white(64, 38))
        .expect("taken");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        hosted
            .fixture
            .state()
            .decoration_shown_insets(id)
            .map(|i| i.top),
        Some(40.0)
    );
    assert_eq!(frame(&hosted.fixture, id), rect(0.0, 0.0, 64.0, 78.0));
    assert_eq!(
        client.configures(toplevel).len(),
        before + 1,
        "no configure of its own after"
    );
}

/// J-4426's U5W reviewer minor (J-4284): the configure the decorations' new insets ask for
/// sends the window's pending state; when that holds other window states (here maximized,
/// set and not sent yet), the configure the decorations were told of is the one sent, of
/// those states, as `follow_sent_configure` would tell it.
#[test]
fn an_insets_configure_that_carries_new_states_is_told_with_them() {
    use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
    let (mut hosted, mut client, toplevel, id) = hosted_window(bar(30));
    let before = client.configures(toplevel).len();
    let surface = hosted
        .fixture
        .state()
        .windows
        .get(id)
        .and_then(|record| record.window().toplevel().cloned())
        .expect("the window's toplevel");
    assert!(
        !hosted.fixture.state().ui.told[&id].states.maximized,
        "told unmaximized"
    );
    surface.with_pending_state(|s| {
        s.states.set(xdg_toplevel::State::Maximized);
    });
    hosted.send(vec![declare(1, 2, bar(40))]);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        client.configures(toplevel).len(),
        before + 1,
        "the insets' configure"
    );
    assert!(
        hosted.fixture.state().ui.told[&id].states.maximized,
        "told the states it sent"
    );
}

/// A press on the title role starts a move: the drag moves the window by itself.
#[test]
fn a_title_role_drag_moves_the_window() {
    let (mut hosted, mut client, _toplevel, id) = hosted_window(bar(30));
    hosted.fixture.drag((20.0, 10.0), (120.0, 60.0));
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        frame(&hosted.fixture, id).origin(),
        Point::new(100.0, 50.0),
        "moved by the drag"
    );
}

/// The pointer on the bar hovers its nodes; off the window, none.
#[test]
fn the_hover_follows_the_pointer() {
    let (mut hosted, mut client, _toplevel, id) = hosted_window(bar(30));
    hosted.fixture.pointer_at(20.0, 10.0);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let hovered = hosted
        .fixture
        .state()
        .ui
        .windows
        .pointer_state(id)
        .expect("known")
        .hovered;
    assert!(
        hovered.contains(&koke_ui::NodeId(2)),
        "the bar: {hovered:?}"
    );
    hosted.fixture.pointer_at(300.0, 300.0);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let state = hosted
        .fixture
        .state()
        .ui
        .windows
        .pointer_state(id)
        .expect("known");
    assert!(state.hovered.is_empty());
}

/// A close role's click asks the window to close (the role's own: no host round trip).
#[test]
fn a_close_role_closes_the_window() {
    let close = UiNode {
        role: Some(UiRole::Close),
        content: UiContent::Icon(UiIcon::Close),
        style: Some(UiStyle {
            width: Some(UiLength::Px(20.0)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(9))
    };
    let mut decoration = bar(30);
    decoration.root.children[0].children.push(close);
    let (mut hosted, mut client, toplevel, id) = hosted_window(decoration);
    let close_at = hosted
        .fixture
        .state()
        .decoration_drawn(id, koke_time::MonoTime::ORIGIN)
        .expect("drawn")
        .revision
        .layout()
        .get(koke_ui::NodeId(9))
        .expect("laid out")
        .frame;
    let (x, y) = (
        close_at.left() + close_at.width() / 2.0,
        close_at.top() + close_at.height() / 2.0,
    );
    hosted.fixture.pointer_at(x, y);
    hosted.fixture.button(BTN_LEFT, true);
    hosted.fixture.button(BTN_LEFT, false);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert!(
        client.close_requested(toplevel),
        "the close role asked the window to close"
    );
}

/// A title change asks the host for the window's rebuild (`Event.ui_state`, a new number
/// each time); the host's answer ends the notice, so the next change is told at once.
#[test]
fn a_title_change_asks_the_host_for_its_rebuild() {
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (toplevel, id) = hosted.map_ssd(&mut client, "one");
    let notices = hosted.notices();
    let [first] = &notices[..] else {
        panic!("one notice: {notices:?}");
    };
    assert_eq!(first.slot, UiSlotId(1));
    assert_eq!(first.window, bridge::policy_window(id));
    assert_eq!((first.revision, first.rebuild_id), (1, 1));
    // The answer: the window's patch of the notice's number.
    hosted.send(vec![Command::UiPatch(UiPatch {
        slot: UiSlotId(1),
        ops: Vec::new(),
        window: Some(bridge::policy_window(id)),
        revision: 1,
        rebuild_id: Some(1),
    })]);
    client.set_title(toplevel, "two").expect("a title");
    client.commit(toplevel).expect("a commit");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let numbers: Vec<u32> = hosted.notices().iter().map(|n| n.rebuild_id).collect();
    assert_eq!(numbers, [2], "the next notice, once the first was answered");
}

/// A client that draws in a desynchronized subsurface alone commits its toplevel no more: its
/// new title is the decoration's with the subsurface's commit.
#[test]
fn a_title_change_is_followed_from_a_subsurfaces_commit() {
    let (mut hosted, mut client, toplevel, id) = hosted_window(rebuilt_bar(30));
    let sub = (client.create_subsurface(toplevel, (0, 0))).expect("a subsurface");
    client.commit(toplevel).expect("a commit");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let [first] = &hosted.notices()[..] else {
        panic!("one notice");
    };
    hosted.send(vec![Command::UiPatch(UiPatch {
        slot: UiSlotId(1),
        ops: Vec::new(),
        window: Some(bridge::policy_window(id)),
        revision: 1,
        rebuild_id: Some(first.rebuild_id),
    })]);
    client.set_title(toplevel, "two").expect("a title");
    (client.attach_subsurface_shm(sub, white(64, 48))).expect("drawn");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    let numbers: Vec<u32> = hosted.notices().iter().map(|n| n.rebuild_id).collect();
    assert_eq!(numbers, [2], "the title's");
    let known = hosted.fixture.state().windows().facts(id);
    assert_eq!(known.map(|facts| &*facts.title), Some("two"));
}

/// The host's connection ends (it closed it here; kokeWM's cut for missed pings ends it the
/// same way) without its process's exit being seen first. A window whose notice was in flight
/// is told again once the next host declares its UI (rebuild's "the host's going"; m6-plan
/// F1's "the host goes while a rebuild waits"): after a host that answered the window before
/// (its reset drops the window's patch), and after one that never did (the same declarations
/// again).
#[test]
fn a_notice_in_flight_when_the_host_goes_is_told_to_the_next_host_that_declares() {
    for answered_before in [true, false] {
        let mut hosted = Hosted::new();
        hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
        let mut client = hosted.fixture.connect().expect("a client");
        let (toplevel, id) = hosted.map_ssd(&mut client, "one");
        let notices = hosted.notices();
        assert_eq!(notices.len(), 1, "the first notice");
        if answered_before {
            hosted.send(vec![Command::UiPatch(UiPatch {
                slot: UiSlotId(1),
                ops: Vec::new(),
                window: Some(bridge::policy_window(id)),
                revision: 1,
                rebuild_id: Some(notices[0].rebuild_id),
            })]);
            client.set_title(toplevel, "two").expect("a title");
            client.commit(toplevel).expect("a commit");
            hosted.fixture.settle(&mut [&mut client]).expect("settled");
            assert_eq!(hosted.notices().len(), 1, "the second notice, in flight");
        }

        let (ours, host) = FakePolicy::pair().expect("a socket pair");
        drop(std::mem::replace(&mut hosted.host, host));
        assert!(
            !hosted.fixture.state_mut().policy_readable(hosted.conn),
            "the connection ended"
        );
        hosted.conn = hosted
            .fixture
            .state_mut()
            .connect_policy(ours)
            .expect("connected");
        hosted.host.hello_in(3);
        assert!(hosted.fixture.state_mut().policy_readable(hosted.conn));
        let _welcome = hosted.host.pending();
        // As the SDK starts a session: its declarations reset, then its own.
        hosted.send(vec![
            Command::ResetDeclarations,
            declare(1, 1, rebuilt_bar(30)),
        ]);
        let notices = hosted.notices();
        let [again] = &notices[..] else {
            panic!("answered before: {answered_before}: told again: {notices:?}");
        };
        assert_eq!(again.window, bridge::policy_window(id));
    }
}

/// J-4772's other end of a connection, CP-M6-4's second run: kokeWM cuts the host itself (a
/// frame over the cap here, which ends the connection, where a body it cannot read is only
/// skipped; a missed ping ends it the same way, `note_policy_connection` seeing the open
/// connection go) with a window's notice in flight: the next host that declares is told the
/// window.
#[test]
fn a_notice_in_flight_when_kokewm_cuts_the_host_is_told_to_the_next_host() {
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_toplevel, id) = hosted.map_ssd(&mut client, "one");
    assert_eq!(hosted.notices().len(), 1, "the first notice, in flight");
    // A length prefix past the cap of a frame.
    hosted.host.send_raw(&[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]);
    assert!(
        !hosted.fixture.state_mut().policy_readable(hosted.conn),
        "kokeWM cut the host"
    );
    assert!(hosted.host.is_closed());
    hosted.fixture.settle(&mut [&mut client]).expect("settled");

    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    hosted.host = host;
    hosted.conn = hosted
        .fixture
        .state_mut()
        .connect_policy(ours)
        .expect("connected");
    hosted.host.hello_in(3);
    assert!(hosted.fixture.state_mut().policy_readable(hosted.conn));
    let _welcome = hosted.host.pending();
    hosted.send(vec![
        Command::ResetDeclarations,
        declare(1, 1, rebuilt_bar(30)),
    ]);
    let notices = hosted.notices();
    let [again] = &notices[..] else {
        panic!("the next host is told the window: {notices:?}");
    };
    assert_eq!(again.window, bridge::policy_window(id));
}

/// I3-1 (CP-M6-4's second run): the supervisor gives up on the host while a window's rebuild
/// notice is in flight. No notice goes after it (none of the one in flight, none for a later
/// title), and the window draws the lifetime stages' tree after a GiveUp: with no copy (no
/// default stage), kokeWM's emergency frame (with a default stage, its tree:
/// `last_good::tests::reset_give_up_hand_over_and_the_second_stage_draw_the_default_stage`).
#[test]
fn a_give_up_with_a_notice_in_flight_tells_no_more_and_draws_the_stage_after_it() {
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (toplevel, id) = hosted.map_ssd(&mut client, "one");
    assert_eq!(hosted.notices().len(), 1, "the first notice, in flight");
    assert!(!hosted.fixture.state().shows_emergency_frame(id));
    hosted.leave(Leave::GiveUp);
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    // The emergency frame's insets ride on a configure of their own (the tree's are other).
    let configures = client.configures(toplevel);
    let (_, last) = configures.last().expect("a configure");
    client
        .ack_configure_and_attach_shm(toplevel, white(last.size.0, last.size.1))
        .expect("taken");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert!(
        hosted.fixture.state().shows_emergency_frame(id),
        "no stage of a copy: the emergency frame"
    );
    client.set_title(toplevel, "two").expect("a title");
    client.commit(toplevel).expect("a commit");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(hosted.notices(), [], "no notice after the GiveUp");
    assert!(hosted.fixture.state().shows_emergency_frame(id));
}

/// A host starts as the C# launcher does: its built-in generation declares a decoration that
/// rebuilds nothing (revision 1), then the user's generation one that rebuilds from the title
/// (revision 2). After such a host went with a notice in flight, the next one's built-in
/// decoration takes the window's notices away (none told of a declaration that rebuilds
/// nothing), and its user's generation is told the window anew, though its revision has the
/// number of the earlier host's (m6-plan F1's e2e `nested_shell_edges`).
#[test]
fn a_next_host_that_starts_on_a_decoration_without_rebuilds_is_told_on_its_own() {
    let start = |hosted: &mut Hosted| {
        hosted.send(vec![Command::ResetDeclarations, declare(1, 1, bar(30))]);
        hosted.send(vec![
            Command::ResetDeclarations,
            declare(1, 2, rebuilt_bar(30)),
        ]);
    };
    let mut hosted = Hosted::new();
    start(&mut hosted);
    let mut client = hosted.fixture.connect().expect("a client");
    let (toplevel, id) = hosted.map_ssd(&mut client, "one");
    let notices = hosted.notices();
    assert_eq!(notices.len(), 1, "the first notice");
    hosted.send(vec![Command::UiPatch(UiPatch {
        slot: UiSlotId(1),
        ops: Vec::new(),
        window: Some(bridge::policy_window(id)),
        revision: 2,
        rebuild_id: Some(notices[0].rebuild_id),
    })]);
    client.set_title(toplevel, "two").expect("a title");
    client.commit(toplevel).expect("a commit");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(hosted.notices().len(), 1, "the second notice, in flight");

    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut hosted.host, host));
    assert!(!hosted.fixture.state_mut().policy_readable(hosted.conn));
    hosted.conn = hosted
        .fixture
        .state_mut()
        .connect_policy(ours)
        .expect("connected");
    hosted.host.hello_in(3);
    assert!(hosted.fixture.state_mut().policy_readable(hosted.conn));
    let _welcome = hosted.host.pending();
    hosted.send(vec![Command::ResetDeclarations, declare(1, 1, bar(30))]);
    assert_eq!(
        hosted.notices(),
        [],
        "no notice of a declaration that rebuilds nothing"
    );
    hosted.send(vec![
        Command::ResetDeclarations,
        declare(1, 2, rebuilt_bar(30)),
    ]);
    let notices = hosted.notices();
    let [again] = &notices[..] else {
        panic!("the window is told anew: {notices:?}");
    };
    assert_eq!(
        (again.window, again.revision),
        (bridge::policy_window(id), 2)
    );
}

/// The host's last batch comes in the same read as its connection's end (it answered its
/// window's notice, or declared its UI again, and exited): what it sent is applied after its
/// going, and the window is still told to the next host that declares the same UI.
#[test]
fn a_batch_read_with_its_hosts_end_does_not_keep_the_next_host_from_being_told() {
    for redeclared in [false, true] {
        let mut hosted = Hosted::new();
        hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
        let mut client = hosted.fixture.connect().expect("a client");
        let (_toplevel, id) = hosted.map_ssd(&mut client, "one");
        let notices = hosted.notices();
        assert_eq!(notices.len(), 1, "the first notice");
        let last = if redeclared {
            vec![Command::ResetDeclarations, declare(1, 1, rebuilt_bar(30))]
        } else {
            vec![Command::UiPatch(UiPatch {
                slot: UiSlotId(1),
                ops: Vec::new(),
                window: Some(bridge::policy_window(id)),
                revision: 1,
                rebuild_id: Some(notices[0].rebuild_id),
            })]
        };
        hosted.host.send(FromPolicy::Commands(last));
        let (ours, host) = FakePolicy::pair().expect("a socket pair");
        drop(std::mem::replace(&mut hosted.host, host));
        assert!(
            !hosted.fixture.state_mut().policy_readable(hosted.conn),
            "the batch and the end, in one read"
        );
        hosted.fixture.settle(&mut [&mut client]).expect("settled");

        hosted.conn = hosted
            .fixture
            .state_mut()
            .connect_policy(ours)
            .expect("connected");
        hosted.host.hello_in(3);
        assert!(hosted.fixture.state_mut().policy_readable(hosted.conn));
        let _welcome = hosted.host.pending();
        hosted.send(vec![
            Command::ResetDeclarations,
            declare(1, 1, rebuilt_bar(30)),
        ]);
        let notices = hosted.notices();
        let [again] = &notices[..] else {
            panic!("redeclared: {redeclared}: the next host is told the window: {notices:?}");
        };
        assert_eq!(again.window, bridge::policy_window(id));
    }
}

/// J-4778 (1), CP-M6-4's second run: the windows are told again once the next host declares
/// its UI (ADR-031 decision 32's note), not on a batch of it with patches alone (that host
/// has declared nothing yet: a slot's patch of the revision kokeWM kept).
#[test]
fn a_next_hosts_batch_of_patches_alone_does_not_tell_the_windows_again() {
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_toplevel, id) = hosted.map_ssd(&mut client, "one");
    assert_eq!(hosted.notices().len(), 1, "the first notice, in flight");

    let (ours, host) = FakePolicy::pair().expect("a socket pair");
    drop(std::mem::replace(&mut hosted.host, host));
    assert!(!hosted.fixture.state_mut().policy_readable(hosted.conn));
    hosted.conn = hosted
        .fixture
        .state_mut()
        .connect_policy(ours)
        .expect("connected");
    hosted.host.hello_in(3);
    assert!(hosted.fixture.state_mut().policy_readable(hosted.conn));
    let _welcome = hosted.host.pending();
    hosted.send(vec![Command::UiPatch(UiPatch {
        slot: UiSlotId(1),
        ops: Vec::new(),
        window: None,
        revision: 1,
        rebuild_id: None,
    })]);
    assert_eq!(hosted.notices(), [], "patches alone declare nothing");
    hosted.send(vec![
        Command::ResetDeclarations,
        declare(1, 1, rebuilt_bar(30)),
    ]);
    let notices = hosted.notices();
    let [again] = &notices[..] else {
        panic!("told once the host declares: {notices:?}");
    };
    assert_eq!(again.window, bridge::policy_window(id));
}

/// A 30 px bar whose fill is `fill`, on a spring.
fn sprung(fill: u32) -> UiDecoration {
    let mut d = bar(30);
    let node = &mut d.root.children[0];
    node.animation = Some(UiAnimation::Spring(UiSpring {
        response: 0.5,
        damping_fraction: 1.0,
    }));
    node.style = Some(UiStyle {
        fill: Some(UiFill::Solid(fill)),
        ..node.style.clone().unwrap_or_default()
    });
    d
}

/// A published change of a sprung fill moves on the draw path: the output asks for frames
/// while it moves, and the motion lands on the new revision's value.
#[test]
fn a_published_change_moves_on_the_draw_path() {
    let (mut hosted, _client, _toplevel, id) = hosted_window(sprung(0xFF00_00FF));
    let output = hosted.fixture.output_id();
    assert!(!hosted.fixture.state().decorations_animating(output));
    hosted.send(vec![declare(1, 2, sprung(0x0000_FFFF))]);
    let state = hosted.fixture.state();
    assert!(
        state.decorations_animating(output),
        "moving: frames asked for"
    );
    let later = koke_time::Clock::now(&crate::app::clock::MonotonicClock)
        .checked_add(Duration::from_secs(5))
        .expect("a time");
    let drawn = state.decoration_drawn(id, later).expect("drawn");
    assert!(drawn.fading.is_empty(), "no node left");
    let counts = state.decoration_counts();
    assert!(
        counts.windows.held.nodes > 0,
        "the revision is held: {counts:?}"
    );
    assert_eq!(counts.motion.moving, 1, "the fill moves");
    let motion = drawn.motion.expect("a motion over the revision");
    let scene = drawn.revision.scene_with(&motion);
    let landed = scene
        .items()
        .iter()
        .find(|i| i.node == koke_ui::NodeId(2) && i.part == koke_ui::Part::Fill)
        .expect("the bar's fill");
    assert_eq!(
        landed.paint,
        koke_ui::Paint::Fill(koke_ui::Fill::Solid(koke_ui::Color(0x0000_FFFF)))
    );
}

/// m7-plan C16-5: the revisions a loop releases leave the loop's thread with the loop (to the
/// layout worker, or dropped at once while none runs): none is kept past it.
#[test]
fn a_loop_keeps_none_of_the_revisions_it_released() {
    use crate::app::ui::revision::drop_hook;
    let (mut hosted, _client, _toplevel, id) = hosted_window(sprung(0xFF00_00FF));
    let first = hosted
        .fixture
        .state()
        .decoration_revision(id)
        .expect("a revision")
        .id();
    drop_hook::watch(first);
    hosted.send(vec![declare(1, 2, sprung(0x0000_FFFF))]);
    let state = hosted.fixture.state();
    assert_ne!(
        state.decoration_revision(id).map(|r| r.id()),
        Some(first),
        "a new revision"
    );
    assert_eq!(state.ui.released_kept(), 0, "none kept past the loop");
    assert!(
        drop_hook::dropped_on(first).is_some(),
        "the first revision let go of"
    );
}

/// The wave 3b integration's wiring of the decorations to the draw path (judgment-log 77):
/// from its publication the draw path draws what a window shows, its scene decoration is
/// the UI's, and its unmap lets the draw path's holdings go.
#[test]
fn the_draw_path_draws_a_published_decoration_until_its_unmap() {
    let (mut hosted, mut client, toplevel, id) = hosted_window(bar(30));
    let state = hosted.fixture.state();
    assert_eq!(
        state.ui_paint.insets(id).map(|i| i.top),
        Some(30),
        "published to the draw path"
    );
    let record = state.windows.get(id).expect("the window");
    let decoration = state
        .scene_decoration(id, record.window())
        .expect("kokeWM decorates it");
    assert_eq!(decoration.ui.window, id, "the UI's decoration");
    client.unmap(toplevel).expect("unmapped");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        hosted.fixture.state().ui_paint.insets(id),
        None,
        "the unmap lets it go"
    );
}

/// The draw path draws a window's decoration with the playback's motion at the frame's
/// target time (`paint::frames::UiMotions`): a redeclared fill moves on its spring, and
/// once it lands nothing moves.
#[test]
fn the_draw_path_takes_the_playback_s_motion() {
    use crate::app::ui::paint::frames::UiMotions;
    let sprung = |fill: u32| {
        let mut d = bar(30);
        let node = &mut d.root.children[0];
        node.animation = Some(UiAnimation::Spring(UiSpring {
            response: 0.5,
            damping_fraction: 1.0,
        }));
        node.style = Some(UiStyle {
            fill: Some(UiFill::Solid(fill)),
            ..node.style.clone().unwrap_or_default()
        });
        d
    };
    let (mut hosted, _client, _toplevel, id) = hosted_window(sprung(0xFF00_00FF));
    hosted.send(vec![declare(1, 2, sprung(0x0000_FFFF))]);
    let state = hosted.fixture.state();
    let now = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
    assert!(
        state.ui.motions_at(now).motion(id).is_some(),
        "the fill moves now"
    );
    let later = now.checked_add(Duration::from_secs(20)).expect("a time");
    assert!(
        state.ui.motions_at(later).fading(id).is_empty(),
        "no node left"
    );
}

/// The wave 3b integration's wiring of the last good copy (m6-plan U10; judgment-log 77): a
/// batch that changes the policy's UI is written to the state directory a second later, and
/// the next session, before any host, draws the copy's now stage.
#[test]
fn a_session_keeps_the_policy_s_ui_and_the_next_starts_on_it() {
    let dir = tempfile::tempdir().expect("a state directory");
    let file = dir.path().join("ui").join("last-good.bin");
    {
        let mut hosted = Hosted::new();
        hosted.fixture.state_mut().start_last_good(Some(dir.path()));
        hosted.send(vec![declare(1, 1, bar(30))]);
        for _ in 0..400 {
            if file.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            hosted.fixture.settle(&mut []).expect("settled");
        }
        assert!(
            file.exists(),
            "the copy is written a second after the batch"
        );
        assert!(
            hosted
                .fixture
                .state()
                .decoration_counts()
                .last_good
                .is_some(),
            "debug ui counts the copy"
        );
    }
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.state_mut().start_last_good(Some(dir.path()));
    let mut client = fixture.connect().expect("a client");
    let toplevel = ssd_toplevel(&mut client, "t");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, white(64, 48))
        .expect("mapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    let id = only_window(&fixture);
    assert!(
        fixture.state().decoration_is_ui(id),
        "the copy's now stage decorates it, no host connected"
    );
    assert_eq!(frame(&fixture, id), rect(0.0, 0.0, 64.0, 78.0));
}

/// How the policy's UI becomes kokeWM's own without a batch of the host's.
#[derive(Copy, Clone, Debug)]
enum Leave {
    HandOver,
    GiveUp,
    SecondStage,
}

impl Hosted {
    /// The policy's UI becomes kokeWM's own by `leave`.
    fn leave(&mut self, leave: Leave) {
        match leave {
            Leave::HandOver => self.fixture.state_mut().toggle_policy_fallback(),
            Leave::GiveUp => self.fixture.state_mut().policy_given_up(),
            Leave::SecondStage => {
                drop(std::mem::replace(
                    &mut self.host,
                    FakePolicy::pair().expect("a socket pair").1,
                ));
                assert!(!self.fixture.state_mut().policy_readable(self.conn));
                let (ours, host) = FakePolicy::pair().expect("a socket pair");
                self.host = host;
                self.conn = self
                    .fixture
                    .state_mut()
                    .connect_policy(ours)
                    .expect("connected");
                self.host.hello_in(2);
                assert!(self.fixture.state_mut().policy_readable(self.conn));
                let _welcome = self.host.pending();
            }
        }
        assert_eq!(
            self.fixture.state().policy_ui().slots().count(),
            0,
            "kokeWM's own UI"
        );
    }

    /// The copy's writes done.
    fn copy_writes(&self) -> u64 {
        self.fixture
            .state()
            .ui
            .last_good
            .as_ref()
            .expect("a copy")
            .counts()
            .writes
    }

    /// Runs the loop until the copy has done `writes` writes.
    fn until_copy_writes(&mut self, writes: u64) {
        for _ in 0..400 {
            if self.copy_writes() >= writes {
                return;
            }
            std::thread::sleep(Duration::from_millis(25));
            self.fixture.settle(&mut []).expect("settled");
        }
        panic!("{} writes of the copy, not {writes}", self.copy_writes());
    }
}

/// CP-M6-3 G2-01 (J-4366, J-4421): a handover, GiveUp or a host of the second stage within
/// the second after a batch does not write kokeWM's own UI (none) into the copy: the write
/// due keeps the tree the user declared last, and the next session starts on it.
fn leaving_within_the_second_keeps_the_last_tree(leave: Leave) {
    use crate::app::ui::last_good::{LastGood, Limits};
    let dir = tempfile::tempdir().expect("a state directory");
    {
        let mut hosted = Hosted::new();
        hosted.fixture.state_mut().start_last_good(Some(dir.path()));
        hosted.send(vec![declare(1, 1, bar(30))]);
        hosted.until_copy_writes(1);
        hosted.send(vec![declare(1, 2, bar(40))]);
        hosted.leave(leave);
        hosted.until_copy_writes(2);
    }
    let census = koke_resource::census::Census::default();
    let (_copy, restored) = LastGood::open(Some(dir.path()), &census, Limits::PLAN);
    let now = restored.now.expect("the now stage");
    let slots: Vec<_> = now
        .declarations
        .slots()
        .map(|(slot, revision, d)| (slot, revision, d.clone()))
        .collect();
    assert_eq!(
        slots,
        [(UiSlotId(1), 2, bar(40))],
        "{leave:?}: the tree the user declared last"
    );
}

#[test]
fn a_handover_within_the_second_keeps_the_last_tree_in_the_copy() {
    leaving_within_the_second_keeps_the_last_tree(Leave::HandOver);
}

#[test]
fn give_up_within_the_second_keeps_the_last_tree_in_the_copy() {
    leaving_within_the_second_keeps_the_last_tree(Leave::GiveUp);
}

#[test]
fn a_second_stage_host_within_the_second_keeps_the_last_tree_in_the_copy() {
    leaving_within_the_second_keeps_the_last_tree(Leave::SecondStage);
}

/// J-4480 (78.4, U6's reviewer): an emergency frame laid out again before a frame has the
/// pointer hit again against its new boxes before it is drawn. Here the frame's pointer state
/// is left behind the pointer after the loop (it went off the frame's nodes while the pointer
/// stays on the close button), so the frame is laid out again before the next frame: it is
/// drawn with the button the pointer is on lit.
#[test]
fn an_emergency_frame_laid_out_before_a_frame_hits_the_pointer_again() {
    use crate::app::ui::emergency::nodes;
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = ssd_toplevel(&mut client, "t");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, white(64, 48))
        .expect("mapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    let id = only_window(&fixture);
    let lit = |fixture: &Fixture| {
        let revision = fixture.state().decoration_revision(id).expect("laid out");
        revision.scene().items().iter().any(|item| {
            item.node == nodes::CLOSE
                && item.part == koke_ui::Part::Fill
                && item.paint
                    == koke_ui::Paint::Fill(koke_ui::Fill::Solid(koke_ui::Color(0xBBBB_C27A)))
        })
    };
    let close = fixture
        .state()
        .decoration_revision(id)
        .expect("laid out")
        .layout()
        .get(nodes::CLOSE)
        .expect("laid out")
        .frame;
    fixture.pointer_at(
        close.left() + close.width() / 2.0,
        close.top() + close.height() / 2.0,
    );
    fixture.settle(&mut [&mut client]).expect("settled");
    assert!(lit(&fixture), "hovered: lit");

    let state = fixture.state_mut();
    assert!(
        state.ui.emergency.pointer_motion(id, None),
        "the frame's pointer left behind"
    );
    state.follow_emergency_frames();
    assert!(lit(&fixture), "hit again before it is drawn");
}

/// CP-M6-3 G2-09 (C-50) through `State`: a redeclared slot's window that drew a diff of its
/// own shows its earlier revision while the host's answer to its new notice is held back;
/// once the answer comes, the window's sprung fill moves on from the color it was drawn with
/// (no jump) to the new one.
#[test]
fn a_redeclaration_holds_the_earlier_revision_until_the_answer_and_moves_on() {
    use koke_policy::contract::ui::{UiOp, UiSetStyle, UiStyleState};
    // The first tree at rest (its diff shows at once); the redeclared one springs, slowly:
    // what it moved between its start and the test's look is little.
    let sprung = |fill: u32, springs: bool| {
        let mut d = rebuilt_bar(30);
        let node = &mut d.root.children[0];
        node.animation = Some(if springs {
            UiAnimation::Spring(UiSpring {
                response: 5.0,
                damping_fraction: 1.0,
            })
        } else {
            UiAnimation::None
        });
        node.style = Some(UiStyle {
            fill: Some(UiFill::Solid(fill)),
            ..node.style.clone().unwrap_or_default()
        });
        d
    };
    let diff = |rebuild_id: u32, revision: u32, fill: u32, id: WindowId| {
        Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops: vec![UiOp::SetStyle(UiSetStyle {
                id: UiNodeId(2),
                state: UiStyleState::Base,
                style: Some(UiStyle {
                    fill: Some(UiFill::Solid(fill)),
                    height: Some(UiLength::Px(30.0)),
                    ..UiStyle::default()
                }),
            })],
            window: Some(bridge::policy_window(id)),
            revision,
            rebuild_id: Some(rebuild_id),
        })
    };
    let fill_of = |state: &crate::app::State, id: WindowId, t: koke_time::MonoTime| {
        let drawn = state.decoration_drawn(id, t).expect("drawn");
        let bar = |scene: &koke_ui::UiScene| {
            scene
                .items()
                .iter()
                .find(|i| i.node == koke_ui::NodeId(2) && i.part == koke_ui::Part::Fill)
                .map(|i| i.paint.clone())
                .expect("the bar's fill")
        };
        match &drawn.motion {
            Some(motion) => bar(&drawn.revision.scene_with(motion)),
            None => bar(drawn.revision.scene()),
        }
    };
    let solid = |c: u32| koke_ui::Paint::Fill(koke_ui::Fill::Solid(koke_ui::Color(c)));
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, sprung(0x0000_00FF, false))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_toplevel, id) = hosted.map_ssd(&mut client, "one");
    let first = hosted.notices();
    assert_eq!(first.len(), 1, "{first:?}");
    hosted.send(vec![diff(first[0].rebuild_id, 1, 0xFF00_00FF, id)]);
    let later = |s: u64| {
        koke_time::Clock::now(&crate::app::clock::MonotonicClock)
            .checked_add(Duration::from_secs(s))
            .expect("a time")
    };
    let a = hosted
        .fixture
        .state()
        .decoration_revision(id)
        .expect("drawn")
        .id();
    assert_eq!(
        fill_of(hosted.fixture.state(), id, later(10)),
        solid(0xFF00_00FF)
    );

    hosted.send(vec![declare(1, 2, sprung(0x00FF_00FF, true))]);
    let state = hosted.fixture.state();
    assert_eq!(
        state.decoration_revision(id).map(|r| r.id()),
        Some(a),
        "the earlier revision while the answer is held back"
    );
    assert_eq!(fill_of(state, id, later(10)), solid(0xFF00_00FF));
    let notices = hosted.notices();
    let [notice] = &notices[..] else {
        panic!("one notice: {notices:?}");
    };
    assert_eq!(notice.revision, 2);

    // Before the answer's publication: its motion starts there, and draws what it starts
    // from at any time before (the wall clock read after the send would depend on the
    // test's speed; wave 4a audit).
    let sent = koke_time::Clock::now(&crate::app::clock::MonotonicClock);
    hosted.send(vec![diff(notice.rebuild_id, 2, 0x0000_FFFF, id)]);
    let state = hosted.fixture.state();
    assert_ne!(state.decoration_revision(id).map(|r| r.id()), Some(a));
    assert_eq!(
        fill_of(state, id, sent),
        solid(0xFF00_00FF),
        "it moves on from the color drawn"
    );
    assert_eq!(
        fill_of(state, id, later(60)),
        solid(0x0000_FFFF),
        "to the answer's"
    );
}

/// CP-M6-3 G2-05 and G3-4: once a node that left a window's revision has faded out, the
/// loop's settle (the clock advanced, nothing published) hands back what its fade held:
/// its nodes in the budget, the pin of the image only it named, and the draw path's ids of
/// its elements.
#[test]
fn a_fade_that_ended_lets_go_of_its_budget_and_its_image() {
    use koke_policy::contract::ui::{UiImageFill, UiPropertyAnimation};
    use koke_policy::contract::{AnimationSpec, DeclareImage};
    let rgba = vec![9; 4 * 4 * 4];
    let image = DeclareImage {
        key: crate::app::policy::images::ImageKey::of(4, 4, 120, &rgba)
            .as_bytes()
            .to_vec(),
        width: 4,
        height: 4,
        scale120: 120,
        rgba,
    };
    let with_badge = || {
        let mut d = bar(30);
        d.root.children[0].children.push(UiNode {
            style: Some(UiStyle {
                width: Some(UiLength::Px(10.0)),
                fill: Some(UiFill::Image(UiImageFill {
                    image_key: image.key.clone(),
                    anchor: None,
                    fit: None,
                    opacity: None,
                })),
                ..UiStyle::default()
            }),
            animations: vec![UiPropertyAnimation {
                property: koke_policy::contract::ui::UiProperty::Layout,
                animation: UiAnimation::Timed(AnimationSpec {
                    effect: koke_policy::contract::Effect::Unspecified,
                    duration_ms: 100,
                    curve: None,
                    params: None,
                    user_effect: None,
                }),
            }],
            ..UiNode::new(UiNodeId(7))
        });
        d
    };
    let mut hosted = Hosted::new();
    hosted
        .host
        .send(koke_policy::contract::FromPolicy::DeclareImage(
            image.clone(),
        ));
    assert!(hosted.fixture.state_mut().policy_readable(hosted.conn));
    hosted.send(vec![declare(1, 1, with_badge())]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_toplevel, id) = hosted.map_ssd(&mut client, "t");
    assert!(hosted.fixture.state().ui.pins_images(id), "pinned");

    hosted.send(vec![declare(1, 2, bar(30))]);
    let state = hosted.fixture.state();
    let fading = state.decoration_counts().windows.held.nodes;
    assert_eq!(
        state.decoration_counts().motion.fading,
        1,
        "the badge fades"
    );
    assert!(state.ui.pins_images(id), "its image is drawn as it fades");
    // The badge's element id, as a frame that draws its fade takes it (wave 4a audit: the
    // draw path's holdings are G3-4's).
    let badge = crate::elements::ui::UiElementKey {
        window: id,
        node: koke_ui::NodeId(7),
        part: koke_ui::Part::Fill,
        piece: 0,
    };
    let fading_id = hosted.fixture.state_mut().ui_paint.element_id(badge);

    let later = koke_time::Clock::now(&crate::app::clock::MonotonicClock)
        .checked_add(Duration::from_secs(5))
        .expect("a time");
    hosted.fixture.state_mut().decorations_settled(later);
    assert_ne!(
        hosted.fixture.state_mut().ui_paint.element_id(badge),
        fading_id,
        "the draw path let go of its element's id"
    );
    let state = hosted.fixture.state();
    assert_eq!(state.decoration_counts().motion.fading, 0, "faded out");
    // The fade held the whole revision it left (CP-M6-4's H5-P1): its tree, the bar and the
    // badge, goes with it, and the window holds its new revision alone.
    let badged = crate::app::ui::convert::tree(&with_badge())
        .expect("a tree")
        .len();
    assert_eq!(
        state.decoration_counts().windows.held.nodes,
        fading - badged,
        "the revision it left let go of"
    );
    assert!(!state.ui.pins_images(id), "its image's pin let go of");
}

/// J-4480's re-hit (verifier): an emergency frame laid out again while its press is held but
/// the pointer is on another window's frame (the loop's, as the press's frame goes unlit, and
/// the one before a frame) does not take the hover from that frame: the pointer is hit again
/// where it is, not on the pressed window.
#[test]
fn an_emergency_frame_relaid_under_a_held_press_keeps_the_hover_where_the_pointer_is() {
    use crate::app::ui::emergency::nodes;
    let mut hosted = Hosted::new();
    let mut a_client = hosted.fixture.connect().expect("a client");
    let a_top = ssd_toplevel(&mut a_client, "a");
    hosted
        .fixture
        .roundtrip(&mut a_client)
        .expect("a roundtrip");
    hosted.place_next(0.0, 0.0);
    hosted
        .fixture
        .roundtrip(&mut a_client)
        .expect("a roundtrip");
    a_client
        .ack_configure_and_attach_shm(a_top, white(64, 48))
        .expect("mapped");
    hosted
        .fixture
        .settle(&mut [&mut a_client])
        .expect("settled");
    let a = only_window(&hosted.fixture);
    let mut b_client = hosted.fixture.connect().expect("a client");
    let b_top = ssd_toplevel(&mut b_client, "b");
    hosted
        .fixture
        .roundtrip(&mut b_client)
        .expect("a roundtrip");
    hosted.place_next(300.0, 0.0);
    hosted
        .fixture
        .roundtrip(&mut b_client)
        .expect("a roundtrip");
    b_client
        .ack_configure_and_attach_shm(b_top, white(64, 48))
        .expect("mapped");
    hosted
        .fixture
        .settle(&mut [&mut a_client, &mut b_client])
        .expect("settled");
    let b = hosted
        .fixture
        .state()
        .windows()
        .iter()
        .map(|(id, _)| id)
        .find(|id| *id != a)
        .expect("two windows");
    assert!(
        hosted.fixture.state().shows_emergency_frame(a),
        "a: the frame"
    );
    assert!(
        hosted.fixture.state().shows_emergency_frame(b),
        "b: the frame"
    );
    let close_at = |fixture: &Fixture, id: WindowId| {
        let close = fixture
            .state()
            .decoration_revision(id)
            .expect("laid out")
            .layout()
            .get(nodes::CLOSE)
            .expect("laid out")
            .frame;
        let origin = frame(fixture, id).origin();
        (
            origin.x() + close.left() + close.width() / 2.0,
            origin.y() + close.top() + close.height() / 2.0,
        )
    };
    let lit = |fixture: &Fixture, id: WindowId| {
        let revision = fixture.state().decoration_revision(id).expect("laid out");
        revision.scene().items().iter().any(|item| {
            item.node == nodes::CLOSE
                && item.part == koke_ui::Part::Fill
                && item.paint
                    == koke_ui::Paint::Fill(koke_ui::Fill::Solid(koke_ui::Color(0xBBBB_C27A)))
        })
    };
    let (ax, ay) = close_at(&hosted.fixture, a);
    let (bx, by) = close_at(&hosted.fixture, b);
    hosted.fixture.pointer_at(ax, ay);
    hosted.fixture.button(BTN_LEFT, true);
    hosted
        .fixture
        .settle(&mut [&mut a_client, &mut b_client])
        .expect("settled");
    assert_eq!(hosted.fixture.state().ui.pressed, Some(a), "a's press held");
    hosted.fixture.pointer_at(bx, by);
    hosted
        .fixture
        .settle(&mut [&mut a_client, &mut b_client])
        .expect("settled");
    let state = hosted.fixture.state_mut();
    assert_eq!(state.ui.hovered, Some(b), "on b");
    assert_eq!(state.ui.pressed, Some(a), "a's press still held");
    assert!(lit(&hosted.fixture, b), "b's button lit");

    let state = hosted.fixture.state_mut();
    state.ui.emergency.remeasure();
    state.follow_emergency_frames();
    assert_eq!(state.ui.hovered, Some(b), "the hover stays on b");
    assert!(lit(&hosted.fixture, b), "b's button still lit");
}

/// C-51 (CP-M6-0): the moving decoration of a window that spills from its output onto the
/// next one asks both outputs for frames (each draws its part of it); that of a window on the
/// first output alone asks the second for none.
#[test]
fn motion_frames_the_output_it_spills_onto() {
    for (x, spills) in [(1250.0, true), (100.0, false)] {
        let mut hosted = Hosted::on(Fixture::two_outputs().expect("a fixture"));
        hosted.send(vec![declare(1, 1, sprung(0xFF00_00FF))]);
        let mut client = hosted.fixture.connect().expect("a client");
        let (_toplevel, _id) = hosted.map_ssd_at(&mut client, "t", (x, 0.0));
        let [first, second] = hosted.fixture.output_ids()[..] else {
            panic!("two outputs");
        };
        let animating = |hosted: &Hosted| {
            let state = hosted.fixture.state();
            [first, second].map(|o| state.decorations_animating(o))
        };
        assert_eq!(animating(&hosted), [false, false], "at {x}: at rest");
        hosted.send(vec![declare(1, 2, sprung(0x0000_FFFF))]);
        assert_eq!(
            animating(&hosted),
            [true, spills],
            "at {x}: frames asked for while it moves"
        );
    }
}

// --- What S11's report reads of the decorations in kokewm's log (m6-s11 2.1). ---

/// The decorations took a declaration that changed the policy's UI.
const TAKEN: &str = "the decorations take the policy's UI";
/// A declaration's tally closed.
const DECLARATION_SETTLED: &str = "the decorations settled a declaration of the policy's UI";
/// A window's configures' revision is shown.
const CONFIGURE_SETTLED: &str = "a window's decoration settled with its configures";
/// A window's shown tree switched its combination.
const SWITCHED: &str = "a window's decoration switched its state set";
/// A rebuild notice went to the host.
const NOTICE: &str = "kokeWM asks the policy to rebuild a window's decoration";
/// The host answered a notice.
const ANSWER: &str = "the policy answered a rebuild of a window's decoration";
/// A window's patch kokeWM dropped (a stale answer among them).
const DROPPED: &str = "dropping a window's UI patch";
/// kokeWM's own UI applies without a host's: what its windows draw.
const OWN_APPLIES: &str = "kokeWM's own UI applies: its windows draw a stage of its copy";

/// Asserts that `event` is S11's pinned line of its message (`testkit::pinned_log`).
fn pinned(event: &crate::testkit::log_capture::LoggedEvent) {
    crate::testkit::pinned_log::assert_pinned(event, &[]);
}

fn field<'e>(event: &'e crate::testkit::log_capture::LoggedEvent, name: &str) -> &'e str {
    event
        .field(name)
        .unwrap_or_else(|| panic!("no field {name} in {event:?}"))
}

/// The tally of a redeclaration of other insets is logged once the window's commit shows
/// the new revision, not before: one window, its insets changed, one configure, one revision
/// settled; the declaration itself is logged as it is taken, with its slots' revisions.
#[test]
fn a_redeclaration_s_tally_is_logged_once_its_commit_shows_it() {
    use crate::testkit::log_capture::capture;
    let (mut hosted, mut client, toplevel, _id) = hosted_window(bar(30));
    let ((), log) = capture(|| {
        hosted.send(vec![declare(1, 2, bar(40))]);
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    let [taken] = &log.lines(TAKEN)[..] else {
        panic!("one declaration taken: {log:?}");
    };
    assert_eq!(
        (field(taken, "slots"), field(taken, "revisions")),
        ("1", "1@2")
    );
    assert_eq!(field(taken, "title_windows"), "0");
    pinned(taken);
    assert!(
        log.lines(DECLARATION_SETTLED).is_empty(),
        "not before the commit: {log:?}"
    );
    let ((), log) = capture(|| {
        client
            .ack_configure_and_attach_shm(toplevel, white(64, 38))
            .expect("taken");
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    let [settled] = &log.lines(DECLARATION_SETTLED)[..] else {
        panic!("one tally: {log:?}");
    };
    let numbers: Vec<&str> = [
        "declarations",
        "windows",
        "insets_changed",
        "configures",
        "settled",
        "timed_out",
    ]
    .into_iter()
    .map(|name| field(settled, name))
    .collect();
    assert_eq!(numbers, ["1", "1", "1", "1", "1", "0"]);
    pinned(settled);
    let [window] = &log.lines(CONFIGURE_SETTLED)[..] else {
        panic!("the window's configure: {log:?}");
    };
    assert_eq!(
        (field(window, "states"), field(window, "configures")),
        ("0", "1")
    );
}

/// A maximize settles with the one configure of its states, and switches the shown tree's
/// combination (maximized: 1 of the space maximized) without a notice to the host; both are
/// logged as the commit shows the revision.
#[test]
fn a_maximize_is_logged_with_its_configure_and_its_switch() {
    use crate::testkit::log_capture::capture;
    use koke_policy::contract::ui::{UiAtom, UiStateAtom, UiStateSpace};
    let mut decoration = bar(30);
    decoration.space = Some(UiStateSpace {
        atoms: vec![UiAtom::State(UiStateAtom::Maximized)],
    });
    let (mut hosted, mut client, toplevel, id) = hosted_window(decoration);
    let ((), log) = capture(|| {
        hosted.send(vec![Command::SetState {
            id: bridge::policy_window(id),
            state: WindowState::Maximized,
            transition: None,
        }]);
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    assert!(
        log.lines(CONFIGURE_SETTLED).is_empty() && log.lines(SWITCHED).is_empty(),
        "not before the commit: {log:?}"
    );
    let (_, configure) = client
        .configures(toplevel)
        .last()
        .cloned()
        .expect("a configure");
    let ((), log) = capture(|| {
        client
            .ack_configure_and_attach_shm(toplevel, white(configure.size.0, configure.size.1))
            .expect("taken");
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    let [settled] = &log.lines(CONFIGURE_SETTLED)[..] else {
        panic!("one configure's revision: {log:?}");
    };
    assert_eq!(
        (
            field(settled, "states"),
            field(settled, "configures"),
            field(settled, "timed_out")
        ),
        ("1", "1", "false")
    );
    let [switched] = &log.lines(SWITCHED)[..] else {
        panic!("one switch: {log:?}");
    };
    assert_eq!((field(switched, "from"), field(switched, "to")), ("0", "1"));
    assert_eq!(field(switched, "window"), field(settled, "window"));
    assert!(log.lines(NOTICE).is_empty(), "no round trip: {log:?}");
    pinned(settled);
    pinned(switched);
}

/// A title change's notice names its cause; the host's answer is logged as taken, and an
/// answer of another notice's number as not taken (stale).
#[test]
fn a_title_s_notice_and_its_answers_are_logged() {
    use crate::testkit::log_capture::capture;
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let ((toplevel, id), log) = capture(|| hosted.map_ssd(&mut client, "one"));
    let [first] = &log.lines(NOTICE)[..] else {
        panic!("the first notice: {log:?}");
    };
    assert_eq!(
        (field(first, "cause"), field(first, "rebuild_id")),
        ("first", "1")
    );
    let answer = |rebuild_id| {
        Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops: Vec::new(),
            window: Some(bridge::policy_window(id)),
            revision: 1,
            rebuild_id: Some(rebuild_id),
        })
    };
    let ((), log) = capture(|| {
        hosted.send(vec![answer(1)]);
        client.set_title(toplevel, "two").expect("a title");
        client.commit(toplevel).expect("a commit");
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    let [taken] = &log.lines(ANSWER)[..] else {
        panic!("one answer: {log:?}");
    };
    assert_eq!(
        (field(taken, "rebuild_id"), field(taken, "taken")),
        ("1", "true")
    );
    let [second] = &log.lines(NOTICE)[..] else {
        panic!("the title's notice: {log:?}");
    };
    assert_eq!(
        (field(second, "cause"), field(second, "rebuild_id")),
        ("title", "2")
    );
    assert_eq!(field(second, "window"), field(first, "window"));
    pinned(taken);
    pinned(second);
    let ((), log) = capture(|| hosted.send(vec![answer(9)]));
    let [stale] = &log.lines(ANSWER)[..] else {
        panic!("one answer: {log:?}");
    };
    assert_eq!(field(stale, "taken"), "false");
    // A window's patch of another revision of the slot is dropped (a stale answer).
    let ((), log) = capture(|| {
        hosted.send(vec![Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops: Vec::new(),
            window: Some(bridge::policy_window(id)),
            revision: 5,
            rebuild_id: Some(2),
        })])
    });
    let [dropped] = &log.lines(DROPPED)[..] else {
        panic!("one patch dropped: {log:?}");
    };
    assert_eq!(field(dropped, "why"), "Stale");
    pinned(dropped);
    assert_eq!(
        field(dropped, "window"),
        field(stale, "window"),
        "every line names the window alike"
    );
    assert_eq!(field(stale, "window"), id.to_string());
}

/// The lines a window's answers held back, as the summary says them.
const ANSWERS_HELD: &str = "kokeWM held back lines of the policy's answers of a window's rebuilds";
/// The lines of a window's patches dropped held back, as the summary says them.
const DROPS_HELD: &str = "kokeWM held back lines of dropping a window's UI patch";

/// J-5088 (1): a host that floods kokeWM with answers and patches kokeWM drops (a broken or
/// hostile one) cannot flood kokewm.log: each window writes at most
/// [`HOST_LINES`](crate::app::policy::HOST_LINES) lines of each a period, and so do the
/// windows not in the world together; the rest are counted, and told in one line per window
/// as it goes (or as the host goes, for those not in the world).
#[test]
fn a_hostile_host_s_flood_of_answers_and_dropped_patches_is_held_back() {
    use crate::app::policy::HOST_LINES;
    use crate::testkit::log_capture::capture;
    use koke_policy::contract::PolicyWindowId;
    const FLOOD: u32 = 40;
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (toplevel, id) = hosted.map_ssd(&mut client, "one");
    let patch = |window, revision, rebuild_id| {
        Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops: Vec::new(),
            window: Some(window),
            revision,
            rebuild_id: Some(rebuild_id),
        })
    };
    let ours = bridge::policy_window(id);
    let ((), log) = capture(|| {
        for n in 0..FLOOD {
            hosted.send(vec![
                patch(ours, 1, 1000 + n),
                patch(ours, 5, n),
                patch(
                    PolicyWindowId {
                        index: 900 + n,
                        generation: 0,
                    },
                    1,
                    n,
                ),
            ]);
        }
    });
    let answers = log.lines(ANSWER);
    assert_eq!(answers.len(), HOST_LINES as usize, "the answers' lines");
    assert!(answers.iter().all(|a| field(a, "taken") == "false"));
    let dropped = log.lines(DROPPED);
    let of = |why: &str| dropped.iter().filter(|d| field(d, "why") == why).count();
    assert_eq!(
        (of("Stale"), of("UnknownWindow")),
        (HOST_LINES as usize, HOST_LINES as usize),
        "the window's lines and those of the windows not in the world: {log:?}"
    );
    assert!(log.lines(ANSWERS_HELD).is_empty() && log.lines(DROPS_HELD).is_empty());

    let ((), log) = capture(|| {
        client.destroy_toplevel(toplevel).expect("destroyed");
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    let held = FLOOD - HOST_LINES;
    let [answers] = &log.lines(ANSWERS_HELD)[..] else {
        panic!("the window's answers held back: {log:?}");
    };
    assert_eq!(
        (
            field(answers, "window"),
            field(answers, "taken"),
            field(answers, "not_taken")
        ),
        (id.to_string().as_str(), "0", held.to_string().as_str())
    );
    let [drops] = &log.lines(DROPS_HELD)[..] else {
        panic!("the window's drops held back: {log:?}");
    };
    assert_eq!(
        (field(drops, "window"), field(drops, "stale")),
        (id.to_string().as_str(), held.to_string().as_str())
    );
    pinned(answers);
    pinned(drops);

    let ((), log) = capture(|| hosted.fixture.state_mut().policy_given_up());
    let [elsewhere] = &log.lines(DROPS_HELD)[..] else {
        panic!("the drops of the windows not in the world: {log:?}");
    };
    assert_eq!(
        (
            field(elsewhere, "window"),
            field(elsewhere, "stale"),
            field(elsewhere, "unknown_window")
        ),
        ("none", "0", held.to_string().as_str())
    );
}

/// GiveUp with the default package's stage in the copy: kokeWM logs that its windows draw
/// the default stage once they do.
#[test]
fn give_up_logs_the_default_stage_its_windows_draw() {
    use crate::testkit::log_capture::capture;
    let dir = tempfile::tempdir().expect("a state directory");
    let mut hosted = Hosted::new();
    hosted.fixture.state_mut().start_last_good(Some(dir.path()));
    hosted.send(vec![declare(
        1,
        1,
        crate::app::ui::emergency::tests::default_package(),
    )]);
    hosted.until_copy_writes(1);
    let mut client = hosted.fixture.connect().expect("a client");
    let (_toplevel, id) = hosted.map_ssd(&mut client, "t");
    let ((), log) = capture(|| {
        hosted.fixture.state_mut().policy_given_up();
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    let [own] = &log.lines(OWN_APPLIES)[..] else {
        panic!("one line: {log:?}");
    };
    assert_eq!(
        (field(own, "stage"), field(own, "cause")),
        ("default", "give_up")
    );
    pinned(own);
    assert!(
        matches!(
            hosted.fixture.state().ui.windows.shown(id),
            Some(crate::app::ui::entity::Shown::Decorated { declared: None, .. })
        ),
        "the window draws kokeWM's own tree"
    );
}

/// A window's map tells the decorations its first configure as one of its own states: its
/// tally is logged with one state change though no maximize or snap happened, which S11's
/// report must not take for one (it counts each window's later tallies alone).
#[test]
fn a_map_s_first_configure_is_logged_as_a_tally_of_its_states() {
    use crate::testkit::log_capture::capture;
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, bar(30))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let ((toplevel, id), log) = capture(|| {
        let mapped = hosted.map_ssd(&mut client, "t");
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
        mapped
    });
    let ((), later) = capture(|| {
        client
            .ack_configure_and_attach_shm(toplevel, white(64, 48))
            .expect("taken");
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    let lines: Vec<_> = log
        .lines(CONFIGURE_SETTLED)
        .into_iter()
        .chain(later.lines(CONFIGURE_SETTLED))
        .collect();
    let [first] = &lines[..] else {
        panic!("one tally of the map: {log:?} {later:?}");
    };
    assert_eq!(field(first, "window"), id.to_string());
    assert_eq!(
        (field(first, "states"), field(first, "configures")),
        ("1", "1")
    );
}

// --- The images the decorations pin (CP-M6-R R2-1, R5-1). ---

/// A 32 by 32 image of `fill` at scale 1 (4 KiB), with its key.
fn image(fill: u8) -> koke_policy::contract::DeclareImage {
    let rgba = vec![fill; 32 * 32 * 4];
    koke_policy::contract::DeclareImage {
        key: crate::app::policy::images::ImageKey::of(32, 32, 120, &rgba)
            .as_bytes()
            .to_vec(),
        width: 32,
        height: 32,
        scale120: 120,
        rgba,
    }
}

/// The policy's store holds one image unpinned (16 MiB of 256 by 256 in the plan's).
fn one_image_unpinned(state: &mut crate::app::State) {
    use crate::app::policy::images::{ImageBudget, ImageStore};
    let budget = ImageBudget {
        bytes: 64 << 10,
        unpinned_bytes: 4 << 10,
        images: 16,
    };
    let census = state.census().clone();
    *state.policy.images_mut() = ImageStore::new(&census, budget);
}

/// Whether the policy's store holds `image`.
fn holds(fixture: &Fixture, image: &koke_policy::contract::DeclareImage) -> bool {
    fixture.state().policy.images().image(&image.key).is_some()
}

/// Two images of `round` past the unpinned budget, and the loop's trim.
fn flood_images(state: &mut crate::app::State, round: u8) {
    for n in 0..2 {
        state
            .policy
            .images_mut()
            .declare(image(round * 10 + n))
            .expect("taken");
    }
    state.trim_policy_images();
}

impl Hosted {
    /// The host declares `image`.
    fn declare_image(&mut self, image: &koke_policy::contract::DeclareImage) {
        self.host.send(FromPolicy::DeclareImage(image.clone()));
        assert!(self.fixture.state_mut().policy_readable(self.conn));
    }
}

/// The default package's decoration with an image node of `key`.
fn default_with_image(key: &[u8]) -> UiDecoration {
    let mut d = crate::app::ui::emergency::tests::default_package();
    d.root.children.push(UiNode {
        content: UiContent::ImageKey(key.to_vec()),
        ..UiNode::new(UiNodeId(99))
    });
    d
}

/// [`bar`] of `top` with an image node of `key` in its bar.
fn bar_with_image(top: u32, key: &[u8]) -> UiDecoration {
    let mut d = bar(top);
    d.root.children[0].children.push(UiNode {
        content: UiContent::ImageKey(key.to_vec()),
        ..UiNode::new(UiNodeId(7))
    });
    d
}

/// CP-M6-R R2-1: the copy's default stage pins its images from kokeWM's start, so that the
/// store does not let go of them while no window draws them (here none is mapped, and two
/// other images pass the unpinned budget): after GiveUp, with no host to name them again,
/// a window draws the default stage with its image.
#[test]
fn the_default_stage_keeps_its_images_until_the_give_up() {
    let dir = tempfile::tempdir().expect("a state directory");
    let pictured = image(1);
    copy_of_a_pictured_default_stage(dir.path(), &pictured);
    let mut fixture = Fixture::new().expect("a fixture");
    one_image_unpinned(fixture.state_mut());
    fixture.state_mut().start_last_good(Some(dir.path()));
    flood_images(fixture.state_mut(), 1);
    assert!(
        holds(&fixture, &pictured),
        "the default stage pins its image"
    );

    fixture.state_mut().policy_given_up();
    let mut client = fixture.connect().expect("a client");
    let id = map_unhosted(&mut fixture, &mut client);
    assert!(
        matches!(
            fixture.state().ui.windows.shown(id),
            Some(crate::app::ui::entity::Shown::Decorated { declared: None, .. })
        ),
        "the window draws the default stage"
    );
    assert!(
        fixture.state().ui.pins_images(id),
        "the window pins the image it draws"
    );
    flood_images(fixture.state_mut(), 2);
    assert!(holds(&fixture, &pictured));
}

/// The copy written in `dir` by a session whose host declared the default package with an
/// image node of `image` (its now stage and its default stage).
fn copy_of_a_pictured_default_stage(
    dir: &std::path::Path,
    image: &koke_policy::contract::DeclareImage,
) {
    let mut hosted = Hosted::new();
    hosted.fixture.state_mut().start_last_good(Some(dir));
    hosted.declare_image(image);
    hosted.send(vec![declare(1, 1, default_with_image(&image.key))]);
    hosted.until_copy_writes(1);
    assert!(
        hosted
            .fixture
            .state()
            .ui
            .last_good
            .as_ref()
            .and_then(|copy| copy.default_stage())
            .is_some(),
        "the copy's default stage names the image"
    );
}

/// A server-side decorated window of a client of `fixture`, mapped with no host to place it.
fn map_unhosted(fixture: &mut Fixture, client: &mut TestClient) -> WindowId {
    let toplevel = ssd_toplevel(client, "t");
    fixture.roundtrip(client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, white(64, 48))
        .expect("mapped");
    fixture.settle(&mut [client]).expect("settled");
    only_window(fixture)
}

/// CP-M6-R R2-1: a default stage whose images the store does not take (here it takes none)
/// is not kokeWM's own tree (a WARN says so): after GiveUp its windows draw the emergency
/// frame, not a tree without its picture.
#[test]
fn a_default_stage_whose_images_are_not_held_leaves_the_emergency_frame() {
    use crate::app::policy::images::{ImageBudget, ImageStore};
    use crate::testkit::log_capture::capture;
    let dir = tempfile::tempdir().expect("a state directory");
    let pictured = image(1);
    copy_of_a_pictured_default_stage(dir.path(), &pictured);
    let mut fixture = Fixture::new().expect("a fixture");
    let census = fixture.state().census().clone();
    *fixture.state_mut().policy.images_mut() = ImageStore::new(
        &census,
        ImageBudget {
            images: 0,
            ..ImageBudget::PLAN
        },
    );
    let ((), log) = capture(|| fixture.state_mut().start_last_good(Some(dir.path())));
    assert_eq!(
        log.lines("kokeWM keeps its own decoration before: the store does not hold the images of its copy's default stage")
            .len(),
        1,
        "{log:?}"
    );
    let ((), log) = capture(|| fixture.state_mut().policy_given_up());
    let [own] = &log.lines(OWN_APPLIES)[..] else {
        panic!("one line: {log:?}");
    };
    assert_eq!(
        (field(own, "stage"), field(own, "cause")),
        ("emergency", "give_up"),
        "the line names the stage the windows draw"
    );
    let mut client = fixture.connect().expect("a client");
    let id = map_unhosted(&mut fixture, &mut client);
    assert!(
        fixture.state().shows_emergency_frame(id),
        "no default stage without its images"
    );
}

/// CP-M6-R R2-1: a default stage the copy's writes take pins its images in place of the one
/// before, which lets go of its own.
#[test]
fn a_new_default_stage_pins_its_images_and_lets_go_of_the_ones_before() {
    let dir = tempfile::tempdir().expect("a state directory");
    let (first, second) = (image(1), image(2));
    let mut hosted = Hosted::new();
    one_image_unpinned(hosted.fixture.state_mut());
    hosted.fixture.state_mut().start_last_good(Some(dir.path()));
    hosted.declare_image(&first);
    hosted.send(vec![declare(1, 1, default_with_image(&first.key))]);
    hosted.until_copy_writes(1);
    flood_images(hosted.fixture.state_mut(), 1);
    assert!(
        holds(&hosted.fixture, &first),
        "the default stage pins its image, no window drawing it"
    );

    hosted.declare_image(&second);
    hosted.send(vec![declare(1, 2, default_with_image(&second.key))]);
    hosted.until_copy_writes(2);
    flood_images(hosted.fixture.state_mut(), 2);
    assert!(holds(&hosted.fixture, &second), "the new stage's image");
    assert!(
        !holds(&hosted.fixture, &first),
        "the stage before let go of its image"
    );
}

/// CP-M6-R R5-1 (J-4889's (a)): the UI handed back keeps its images pinned until its windows
/// show it, though a batch changes the UI meanwhile (here a slot no window matches, while
/// the window waits for its configure's commit to show the handed-back tree's insets); once
/// the window shows it, its own pins keep the image, and once the window went nothing does.
#[test]
fn a_handed_back_uis_image_stays_until_its_window_shows_it() {
    let pictured = image(1);
    let mut hosted = Hosted::new();
    one_image_unpinned(hosted.fixture.state_mut());
    hosted.declare_image(&pictured);
    hosted.send(vec![declare(1, 1, bar_with_image(30, &pictured.key))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (toplevel, id) = hosted.map_ssd(&mut client, "t");
    assert!(hosted.fixture.state().ui.pins_images(id), "pinned");
    let take_configure = |hosted: &mut Hosted, client: &mut TestClient| {
        hosted.fixture.roundtrip(client).expect("a roundtrip");
        let (_, configure) = client
            .configures(toplevel)
            .last()
            .cloned()
            .expect("a configure");
        client
            .ack_configure_and_attach_shm(toplevel, white(configure.size.0, configure.size.1))
            .expect("taken");
        hosted.fixture.settle(&mut [client]).expect("settled");
    };

    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    take_configure(&mut hosted, &mut client);
    assert!(
        hosted.fixture.state().shows_emergency_frame(id),
        "handed over"
    );
    flood_images(hosted.fixture.state_mut(), 1);
    assert!(holds(&hosted.fixture, &pictured), "the kept UI's image");

    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.fixture.settle(&mut []).expect("settled");
    assert!(
        hosted.fixture.state().shows_emergency_frame(id),
        "the window waits for its configure's commit"
    );
    let mut elsewhere = bar(20);
    elsewhere.window_match = Some(koke_policy::contract::WindowMatch {
        app_id: "elsewhere".into(),
        roles: Vec::new(),
    });
    hosted.send(vec![declare(2, 1, elsewhere)]);
    flood_images(hosted.fixture.state_mut(), 2);
    assert!(
        holds(&hosted.fixture, &pictured),
        "the handed-back UI's image, before its window shows it"
    );

    take_configure(&mut hosted, &mut client);
    assert!(!hosted.fixture.state().shows_emergency_frame(id), "shown");
    assert!(hosted.fixture.state().ui.pins_images(id), "pinned");
    flood_images(hosted.fixture.state_mut(), 3);
    assert!(holds(&hosted.fixture, &pictured), "its window's pin");
    // Its window shows it: the handed-back UI's pins went, and a slot no window draws pins
    // nothing again (the audit of CP-M6-R: the release itself).
    let other = image(2);
    hosted.declare_image(&other);
    let mut nowhere = bar_with_image(20, &other.key);
    nowhere.window_match = Some(koke_policy::contract::WindowMatch {
        app_id: "elsewhere".into(),
        roles: Vec::new(),
    });
    hosted.send(vec![declare(3, 1, nowhere)]);
    flood_images(hosted.fixture.state_mut(), 5);
    assert!(
        !holds(&hosted.fixture, &other),
        "a slot no window draws, once the window shows the UI handed back"
    );
    assert!(holds(&hosted.fixture, &pictured), "its window's pin still");

    client.destroy_toplevel(toplevel).expect("destroyed");
    hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    flood_images(hosted.fixture.state_mut(), 4);
    assert!(
        !holds(&hosted.fixture, &pictured),
        "let go of once nothing shows it"
    );
}

/// CP-M6-R R5-1 (J-5264): a UI handed back with no window to wait for lets go of its pins at
/// the next loop's end (a slot no window draws pins nothing), not at a later batch.
#[test]
fn a_ui_handed_back_with_no_window_lets_go_of_its_pins_at_the_loop_s_end() {
    let pictured = image(1);
    let mut hosted = Hosted::new();
    one_image_unpinned(hosted.fixture.state_mut());
    hosted.declare_image(&pictured);
    hosted.send(vec![declare(1, 1, bar_with_image(30, &pictured.key))]);
    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.fixture.settle(&mut []).expect("settled");
    flood_images(hosted.fixture.state_mut(), 1);
    assert!(holds(&hosted.fixture, &pictured), "the kept UI's image");

    hosted.fixture.state_mut().toggle_policy_fallback();
    hosted.fixture.settle(&mut []).expect("settled");
    flood_images(hosted.fixture.state_mut(), 2);
    assert!(
        !holds(&hosted.fixture, &pictured),
        "no window waits for the UI handed back"
    );
}

/// CP-M6-R B1-1 (J-5159): a window's unmap tells the lines its answers and its patches
/// dropped held back, one line each, and its next mapping starts on a fresh budget.
#[test]
fn an_unmap_tells_both_held_summaries_and_a_remap_starts_a_fresh_budget() {
    use crate::app::policy::HOST_LINES;
    use crate::testkit::log_capture::capture;
    const FLOOD: u32 = 40;
    let mut hosted = Hosted::new();
    hosted.send(vec![declare(1, 1, rebuilt_bar(30))]);
    let mut client = hosted.fixture.connect().expect("a client");
    let (toplevel, id) = hosted.map_ssd(&mut client, "one");
    let ours = bridge::policy_window(id);
    let patch = |revision, rebuild_id| {
        Command::UiPatch(UiPatch {
            slot: UiSlotId(1),
            ops: Vec::new(),
            window: Some(ours),
            revision,
            rebuild_id: Some(rebuild_id),
        })
    };
    let ((), _flood) = capture(|| {
        for n in 0..FLOOD {
            hosted.send(vec![patch(1, 1000 + n), patch(5, n)]);
        }
    });

    let ((), log) = capture(|| {
        client.unmap(toplevel).expect("unmapped");
        hosted.fixture.roundtrip(&mut client).expect("a roundtrip");
        hosted.fixture.settle(&mut [&mut client]).expect("settled");
    });
    let held = (FLOOD - HOST_LINES).to_string();
    let [answers] = &log.lines(ANSWERS_HELD)[..] else {
        panic!("the window's answers held back: {log:?}");
    };
    assert_eq!(
        (field(answers, "window"), field(answers, "not_taken")),
        (id.to_string().as_str(), held.as_str())
    );
    let [drops] = &log.lines(DROPS_HELD)[..] else {
        panic!("the window's drops held back: {log:?}");
    };
    assert_eq!(
        (field(drops, "window"), field(drops, "stale")),
        (id.to_string().as_str(), held.as_str())
    );
    pinned(drops);

    client
        .ack_configure_and_attach_shm(toplevel, white(64, 48))
        .expect("mapped again");
    hosted.fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(only_window(&hosted.fixture), id, "the same window");
    assert!(hosted.fixture.state().windows().is_mapped(id));
    let ((), log) = capture(|| {
        for n in 0..HOST_LINES {
            hosted.send(vec![patch(5, n)]);
        }
    });
    assert_eq!(
        log.lines(DROPPED).len(),
        HOST_LINES as usize,
        "a fresh budget: {log:?}"
    );
    assert!(
        log.lines(ANSWERS_HELD).is_empty() && log.lines(DROPS_HELD).is_empty(),
        "nothing held back: {log:?}"
    );
}

/// m7-plan C16-1: a layout worker that could not start lays nothing out, in the loop or off
/// it (the trees it would lay out draw the emergency frame: `UiWindows`'s tests).
#[test]
fn a_runner_whose_worker_did_not_start_lays_nothing_out() {
    use crate::app::ui::layouts::LayoutRunner;
    let runner: crate::app::ui::layouts::worker::WorkerRunner =
        crate::app::ui::layouts::worker::WorkerRunner::stopped();
    assert!(!runner.running());
    assert!(runner.poll().is_empty());
}

/// m7-plan 4.11, C16-1: a loop where one unit of the decorations' work alone took more than
/// the UI share is counted; on a clock within it, none is.
#[test]
fn a_loop_whose_unit_alone_overran_the_ui_share_is_counted() {
    use crate::app::ui::ui_clock::fake::TickingCpu;
    let mut fixture = Fixture::new().expect("a fixture");
    fixture
        .state_mut()
        .set_decoration_cpu(std::rc::Rc::new(TickingCpu::new(Duration::from_micros(10))));
    let mut client = fixture.connect().expect("a client");
    let toplevel = ssd_toplevel(&mut client, "t");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    client
        .ack_configure_and_attach_shm(toplevel, white(64, 48))
        .expect("mapped");
    fixture.settle(&mut [&mut client]).expect("settled");
    assert_eq!(
        fixture.state().decoration_clock_exceptions(),
        0,
        "10 µs a unit"
    );

    fixture
        .state_mut()
        .set_decoration_cpu(std::rc::Rc::new(TickingCpu::new(Duration::from_millis(1))));
    client.set_title(toplevel, "u").expect("a title");
    client.commit(toplevel).expect("a commit");
    fixture.settle(&mut [&mut client]).expect("settled");
    assert!(
        fixture.state().decoration_clock_exceptions() > 0,
        "a publication of 1 ms"
    );
}

mod captured;
mod held_grab;
mod loop_audit;
mod loop_budget;
mod motion_outputs;
mod motion_target;
mod names;
mod rounded_input;
#[cfg(feature = "gpu-tests")]
mod rounded_input_gpu;
mod text_shadow_reach;
mod ui_clock_budget;
mod window_icons;
mod worker_ends;

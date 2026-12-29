// SPDX-License-Identifier: GPL-3.0-or-later
//! O2's L1 in the app: a declared mode's frame, given to DRAW's part of the render path as
//! INPUT would give it (`State::draw_declared_frame`; the whole path from an open mode is
//! `app::policy::tests::tier4_overview_drawn`'s), becomes its output's scene and elements,
//! fx's windows in place (K6's gate through the seam of the cards' pictures) and the hit list
//! of the frame drawn; the paths' gates; the thumbnails' passes and a device loss.

use std::collections::BTreeSet;

use koke_geom::{GlobalLogical, OutputPhysical, Point, Rect, Size};
use koke_policy::contract::{
    Command, GridCell, GroupDecl, GroupId as PolicyGroupId, PolicyOutputId,
};
use koke_resource::retire::GpuPoint;
use koke_time::Clock as _;
use smithay::backend::renderer::element::Element as _;
use tempfile::TempDir;

use super::modes::{Look, evaluate_on, group, rect, template, unit_onto, window_of};
use crate::app::effects::{Effect, PassEffects, PassKind};
use crate::app::overview::declared::facts::DrawPath;
use crate::app::overview::declared::mode::{Source, View};
use crate::app::overview::declared::scene::{Frame, Node};
use crate::app::overview_draw::gate::Admission;
use crate::app::overview_draw::nodes::OpenFrame;
use crate::app::policy::bridge::{Effect as Apply, policy_window};
use crate::app::thumbnails::Resolved;
use crate::app::trial::{BuildId, TrialPlace, TrialState, Trials};
use crate::elements::declared::{NodeContent, NodePicture};
use crate::elements::effect::{SdfShape, ThumbnailKey};
use crate::elements::overlay::{OverlayCache, output_elements};
use crate::elements::scene::{OutputElement, SceneSnapshot, SceneThumbnail};
use crate::fx::InPlace;
use crate::input::OutputId;
use crate::testkit::fixture::Fixture;
use crate::testkit::recording::RecordingRenderer;
use crate::wm::WindowId;
use crate::wm::ops::WmOp;

/// The fixture's output's physical size.
fn size(fixture: &Fixture) -> (f64, f64) {
    let frame = fixture
        .state()
        .output_frame(fixture.output_id())
        .expect("the output");
    let size = frame.physical_size();
    (f64::from(size.w()), f64::from(size.h()))
}

/// Maps a window of `client` placed at `rest`; its id.
fn placed_window(
    fixture: &mut Fixture,
    client: &mut crate::testkit::client::TestClient,
    rest: Rect<f64, GlobalLogical>,
) -> WindowId {
    fixture.map_toplevel(client).expect("a toplevel");
    let id = fixture.state().windows().focus().expect("the window");
    fixture
        .state_mut()
        .apply_effect(Apply::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(client).expect("a roundtrip");
    id
}

fn logical(x: f64, y: f64, w: f64, h: f64) -> Rect<f64, GlobalLogical> {
    Rect::new(Point::new(x, y), Size::new(w, h).expect("a size")).expect("a rect")
}

/// Groups 1 and 2 on the grid's first row, `windows` in group 1, the output showing it.
fn two_groups(fixture: &mut Fixture, windows: &[WindowId]) {
    let output = PolicyOutputId(fixture.output_id().0);
    let groups = (0..2)
        .map(|i| GroupDecl {
            id: PolicyGroupId(i + 1),
            name: format!("{}", i + 1),
            output: None,
            cell: Some(GridCell { column: i, row: 0 }),
        })
        .collect();
    let mut commands = vec![Command::DeclareGroups(groups)];
    commands.extend(windows.iter().map(|&id| Command::SetGroup {
        id: policy_window(id),
        group: Some(PolicyGroupId(1)),
    }));
    commands.push(Command::ActivateGroup {
        output,
        group: PolicyGroupId(1),
        transition: None,
    });
    fixture.state_mut().apply_commands(commands, 2);
}

/// The fixture's output draws `nodes` of a mode over `source` (an open of instance 1): its
/// scene's declared part.
fn draw(fixture: &mut Fixture, source: Source, nodes: Vec<Node>) -> SceneSnapshot {
    draw_as(fixture, source, nodes, 1, 1)
}

/// As [`draw`], of the open whose drawing is `drawing` (the instance it began with) at
/// `instance` (a turn-back's is new).
fn draw_as(
    fixture: &mut Fixture,
    source: Source,
    nodes: Vec<Node>,
    drawing: u32,
    instance: u32,
) -> SceneSnapshot {
    let output = fixture.output_id();
    let cards = nodes.iter().any(|n| n.view == View::Window);
    let state = fixture.state_mut();
    state.effect_uses.begin_scene(output);
    let declared = state.draw_declared_frame(
        output,
        Some(OpenFrame {
            nodes,
            source,
            background: 0x1a1a1aff,
            instance,
            drawing,
            cards,
            carried: Vec::new(),
        }),
    );
    SceneSnapshot {
        declared,
        ..SceneSnapshot::default()
    }
}

/// The fixture's output draws no declared mode.
fn close(fixture: &mut Fixture) {
    let output = fixture.output_id();
    fixture.state_mut().draw_declared_frame(output, None);
}

/// An expo-like frame of groups 1 and 2 on the output: group 1 in the left half (nearer, its
/// map the one given), group 2 in the right half (farther, at brightness 0.5).
fn two_tiles(
    fixture: &Fixture,
    left: koke_geom::Homography<OutputPhysical, OutputPhysical>,
) -> Vec<Node> {
    let (w, h) = size(fixture);
    let output = rect(0.0, 0.0, w, h);
    evaluate_on(
        (w, h),
        Source::GroupGrid,
        vec![template(View::Group, true, 0)],
        &[
            Look::each(vec![left, unit_onto(rect(w / 2.0, 0.0, w / 2.0, h / 2.0))])
                .depths(vec![1.0, 2.0])
                .brightness(vec![1.0, 0.5]),
        ],
        &[group(1, output), group(2, output)],
    )
}

/// The hits are what the output shows: a node drawn partly off its output (a tile reaching
/// past the left edge) is hit on the output, but not at a point beyond it (the pointer on the
/// output beside it, where nothing of the mode shows; JOIN's verifier).
#[test]
fn a_node_past_its_output_is_hit_on_the_output_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (w, h) = size(&fixture);
    let output = fixture.output_id();
    let tiles = two_tiles(&fixture, unit_onto(rect(-w / 2.0, 0.0, w, h)));
    let _ = draw(&mut fixture, Source::GroupGrid, tiles);
    let frame = fixture.state().output_frame(output).expect("the output");
    let k = frame.scale().as_f64();
    let origin = frame.origin();
    let global = |x: f64, y: f64| {
        Point::<f64, GlobalLogical>::new(
            x / k + f64::from(origin.x()),
            y / k + f64::from(origin.y()),
        )
    };
    let hits = (fixture.state())
        .declared_overview_hits(output)
        .expect("the hits");
    assert!(
        hits.hit_global(global(w / 8.0, h / 2.0), &frame).is_some(),
        "on the output"
    );
    assert!(
        hits.frame().hit(Point::new(-w / 8.0, h / 2.0)).is_some(),
        "the node reaches past the edge"
    );
    assert_eq!(
        hits.hit_global(global(-w / 8.0, h / 2.0), &frame),
        None,
        "nothing of the mode shows there"
    );
}

/// A frame of groups drawn from their thumbnails becomes the output's scene, nearest first:
/// each node its group's shown windows where they rest, its map, its clip (the output), its
/// tint, a namespace of its own; the background over the whole output. Its elements draw each
/// thumbnail through the node's map, cut at the clip: a window half off the output samples the
/// half of its thumbnail that shows.
#[test]
fn a_declared_frame_becomes_the_outputs_scene_nearest_first() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let id = placed_window(&mut fixture, &mut client, logical(-32.0, 100.0, 64.0, 48.0));
    two_groups(&mut fixture, &[id]);
    let (w, h) = size(&fixture);
    let half = unit_onto(rect(0.0, 0.0, w / 2.0, h / 2.0));
    let nodes = two_tiles(&fixture, half);
    let output = fixture.output_id();
    let mut scene = draw(&mut fixture, Source::GroupGrid, nodes);
    let declared = scene.declared.as_mut().expect("the declared mode's scene");
    assert!(declared.hides_behind(), "#1A1A1AFF");
    assert_eq!(declared.nodes.len(), 2);
    let parts: BTreeSet<usize> = declared.nodes.iter().map(|n| n.part).collect();
    assert_eq!(parts.len(), 2, "a namespace each");
    assert_eq!(
        declared.nodes[1].tint,
        [0.5, 0.5, 0.5, 1.0],
        "group 2, farther"
    );
    let near_map = declared.nodes[0].map;
    assert_eq!(
        near_map.rows(),
        [[0.5, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 1.0]],
        "group 1's clip (the output) onto its half"
    );
    let NodeContent::Thumbnails { windows: none, .. } = &declared.nodes[1].content else {
        panic!("group 2 from thumbnails");
    };
    assert!(none.is_empty(), "group 2 has no window");
    let NodeContent::Thumbnails {
        windows, panels, ..
    } = &mut declared.nodes[0].content
    else {
        panic!("group 1 from thumbnails");
    };
    assert!(!*panels);
    assert_eq!(windows.len(), 1, "group 1's window");

    let key = ThumbnailKey(9301);
    let mut renderer = RecordingRenderer::new();
    renderer.add_thumbnail(key, (32, 24).into());
    let loc = windows[0].loc;
    windows[0].picture = Some(NodePicture::Thumbnail(SceneThumbnail {
        key,
        rest: Rect::new(loc, Size::new(64.0, 48.0).expect("a size")).expect("a rect"),
        revision: 1,
        decodes: Vec::new(),
        names: crate::capture::AllNames::default(),
    }));
    let frame = fixture.state().output_frame(output).expect("the output");
    let placed = output_elements(&mut renderer, &scene, &frame, &mut OverlayCache::new())
        .expect("the elements");
    let pictures: Vec<_> = (placed.elements.iter())
        .filter_map(|e| match e {
            OutputElement::Picture(plane) => Some(plane),
            _ => None,
        })
        .collect();
    let [plane] = pictures.as_slice() else {
        panic!("one thumbnail: {:?}", placed.elements);
    };
    let k = frame.scale().as_f64();
    let origin = frame.origin();
    let rest = rect(
        (loc.x() - f64::from(origin.x())) * k,
        (loc.y() - f64::from(origin.y())) * k,
        64.0 * k,
        48.0 * k,
    );
    let cut = rest
        .intersection(&rect(0.0, 0.0, w, h))
        .expect("a part shows");
    assert!(cut.width() < rest.width(), "a part is off the output");
    assert_eq!(plane.effect().area.rect, cut, "cut at the clip");
    assert_eq!(
        plane.effect().transform.rows(),
        near_map.rows(),
        "the node's map"
    );
    assert_eq!(plane.effect().tint, [1.0; 4]);
    let src = plane.src();
    let per = 32.0 / rest.width();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert!(
        near(src.loc.x, (cut.left() - rest.left()) * per)
            && near(src.size.w, cut.width() * per)
            && near(src.size.h, 24.0),
        "the part of the 32x24 thumbnail that shows: {src:?}"
    );
    assert!(
        matches!(placed.elements.last(), Some(OutputElement::Solid(_))),
        "the background behind it all"
    );
    drop(client);
}

fn check_expo_projection(rotation: f64, tilt: crate::fx::Tilt) {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let id = placed_window(&mut fixture, &mut client, logical(200.0, 100.0, 64.0, 48.0));
    two_groups(&mut fixture, &[id]);
    fixture.state_mut().fx_mut().set_rotation(id, rotation);
    fixture.state_mut().fx_mut().set_tilt(id, tilt);
    let desktop = fixture
        .state()
        .window_projection(id)
        .expect("a turned window");
    let frame = fixture
        .state()
        .output_frame(fixture.output_id())
        .expect("the output");
    let (w, h) = size(&fixture);
    let nodes = two_tiles(&fixture, unit_onto(rect(0.0, 0.0, w / 2.0, h / 2.0)));
    let mut scene = draw(&mut fixture, Source::GroupGrid, nodes);
    let declared = scene.declared.as_mut().expect("the declared mode's scene");
    let NodeContent::Thumbnails { windows, .. } = &mut declared.nodes[0].content else {
        panic!("group 1 from thumbnails");
    };
    // The frame sets the pivot even when the picture extends past its left edge.
    let rest = logical(192.0, 100.0, 72.0, 48.0);
    let key = ThumbnailKey(9302);
    let mut renderer = RecordingRenderer::new();
    renderer.add_thumbnail(key, (36, 24).into());
    windows[0].picture = Some(NodePicture::Thumbnail(SceneThumbnail {
        key,
        rest,
        revision: 1,
        decodes: Vec::new(),
        names: crate::capture::AllNames::default(),
    }));
    let placed = output_elements(&mut renderer, &scene, &frame, &mut OverlayCache::new())
        .expect("the elements");
    let effect = placed
        .elements
        .iter()
        .find_map(|e| match e {
            OutputElement::Picture(plane) => Some(plane.effect()),
            _ => None,
        })
        .expect("the thumbnail");
    let shown = effect
        .transform
        .project(effect.area.rect)
        .expect("the tile projection");
    let turned = desktop.project(rest).expect("the desktop projection");
    let scale = frame.scale().as_f64() / 2.0;
    for (actual, corner) in shown.corners().into_iter().zip(turned.corners()) {
        assert!(
            (actual.x() - corner.x() * scale).abs() < 1e-6
                && (actual.y() - corner.y() * scale).abs() < 1e-6,
            "tile corner {actual:?}, desktop corner {corner:?} at scale {scale}"
        );
    }
}

#[test]
fn expo_preserves_a_windows_2d_rotation() {
    check_expo_projection(std::f64::consts::FRAC_PI_2, crate::fx::Tilt::default());
}

#[test]
fn expo_preserves_a_windows_combined_2d_and_3d_rotation() {
    check_expo_projection(0.3, crate::fx::Tilt::default().rotated(0.7, -0.4));
}

#[test]
fn a_turn_applies_to_the_group_but_not_the_same_windows_switcher_card() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let id = placed_window(&mut fixture, &mut client, logical(200.0, 100.0, 64.0, 48.0));
    fixture.state_mut().fx_mut().set_rotation(id, 0.3);
    let nodes = lifting(&fixture, &[(id, rect(200.0, 100.0, 64.0, 48.0))], vec![1.0]);
    let scene = draw(&mut fixture, Source::ShownOutputWindows, nodes);
    let declared = scene.declared.expect("the mode");
    let projection = |card| {
        declared
            .nodes
            .iter()
            .find_map(|node| match &node.content {
                NodeContent::Thumbnails {
                    windows,
                    card: is_card,
                    ..
                } if *is_card == card => Some(windows[0].projection),
                _ => None,
            })
            .expect("the window")
    };
    assert_eq!(projection(true), None);
    assert_eq!(projection(false), fixture.state().window_projection(id));
}

/// The hit list is the frame drawn, with its open's instance: its nodes' hits, the pointer
/// mapped from the global space onto the output; the next frame drawn replaces it; gone with
/// the mode (that a frame evaluated but not drawn changes nothing is
/// `tier4_overview_drawn`'s).
#[test]
fn the_hits_are_the_frame_drawn() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (w, h) = size(&fixture);
    let output = fixture.output_id();
    let first = two_tiles(&fixture, unit_onto(rect(0.0, 0.0, w / 2.0, h / 2.0)));
    let _ = draw(&mut fixture, Source::GroupGrid, first.clone());
    let probes = [
        Point::<f64, OutputPhysical>::new(w / 4.0, h / 4.0),
        Point::new(3.0 * w / 4.0, h / 4.0),
        Point::new(w / 4.0, 3.0 * h / 4.0),
    ];
    let drawn = Frame {
        nodes: first,
        ..Frame::default()
    };
    let check = |fixture: &Fixture, frame: &Frame| {
        let hits = fixture
            .state()
            .declared_overview_hits(output)
            .expect("the hits");
        assert_eq!(hits.instance(), 1);
        assert_eq!(hits.frame().nodes.len(), frame.nodes.len());
        for p in probes {
            assert_eq!(hits.hit(p), frame.hit(p), "{p:?}");
        }
    };
    check(&fixture, &drawn);
    assert!(drawn.hit(probes[0]).is_some() && drawn.hit(probes[2]).is_none());
    let frame = fixture.state().output_frame(output).expect("the output");
    let hits = fixture
        .state()
        .declared_overview_hits(output)
        .expect("the hits");
    let k = frame.scale().as_f64();
    let origin = frame.origin();
    let global = Point::<f64, GlobalLogical>::new(
        probes[1].x() / k + f64::from(origin.x()),
        probes[1].y() / k + f64::from(origin.y()),
    );
    assert_eq!(hits.hit_global(global, &frame), drawn.hit(probes[1]));
    assert!(
        hits.frame()
            .hit_where(probes[0], |n| n.view == View::Window)
            .is_none()
    );

    let moved = two_tiles(&fixture, unit_onto(rect(0.0, h / 2.0, w / 2.0, h / 2.0)));
    let _ = draw(&mut fixture, Source::GroupGrid, moved.clone());
    let moved = Frame {
        nodes: moved,
        ..Frame::default()
    };
    check(&fixture, &moved);

    close(&mut fixture);
    assert!(fixture.state().declared_overview_hits(output).is_none());
}

/// The windows in place are fx's while the mode shows (not the scene's nodes): each window
/// item at its alpha, the unique whole one in front (K6 of judgment-log 142). They are the open
/// mode's (J-6993): a frame of this module's without the mode leaves them, and the mode's end
/// lets them go (`app::overview::tests`, `the_in_place_emphasis_ends_with_the_declared_mode`).
#[test]
fn the_windows_in_place_are_drawn_by_fx() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let a = placed_window(&mut fixture, &mut client, logical(0.0, 0.0, 64.0, 48.0));
    let b = placed_window(&mut fixture, &mut client, logical(100.0, 0.0, 64.0, 48.0));
    let (w, h) = size(&fixture);
    let content = rect(0.0, 0.0, 64.0, 48.0);
    let nodes = evaluate_on(
        (w, h),
        Source::ShownOutputWindows,
        vec![template(View::WindowsInPlace, true, 0)],
        &[Look::each(vec![unit_onto(content); 2]).alphas(vec![0.7, 1.0])],
        &[window_of(a, content), window_of(b, content)],
    );
    let scene = draw(&mut fixture, Source::ShownOutputWindows, nodes);
    assert!(scene.declared.expect("the mode").nodes.is_empty());
    assert_eq!(
        fixture.state().fx.in_place(),
        Some(&InPlace {
            alphas: [(a, 0.7)].into(),
            front: Some(b),
        })
    );
    close(&mut fixture);
    assert_eq!(
        fixture.state().fx.in_place().and_then(|p| p.front),
        Some(b),
        "the mode's, not DRAW's"
    );
    drop(client);
}

/// A popup of `toplevel` at `at` (of its window's geometry) of `size`, mapped.
fn mapped_popup(
    fixture: &mut Fixture,
    client: &mut crate::testkit::client::TestClient,
    toplevel: crate::testkit::client::ClientToplevel,
    at: (i32, i32),
    size: (i32, i32),
) {
    use crate::testkit::client::{PopupParent, PopupSpec, ShmContents};
    let spec = PopupSpec::at(at, size);
    let popup = (client.create_popup(PopupParent::Toplevel(toplevel), spec)).expect("a popup");
    client.commit_popup(popup).expect("the initial commit");
    fixture.roundtrip(client).expect("a roundtrip");
    let contents = ShmContents::SizedPattern {
        width: size.0,
        height: size.1,
    };
    (client.ack_popup_and_attach(popup, contents)).expect("mapped");
    fixture.roundtrip(client).expect("a roundtrip");
}

/// Maps a window of `client` placed at `rest`; its id and its toplevel.
fn placed_toplevel(
    fixture: &mut Fixture,
    client: &mut crate::testkit::client::TestClient,
    rest: Rect<f64, GlobalLogical>,
) -> (WindowId, crate::testkit::client::ClientToplevel) {
    let toplevel = fixture.map_toplevel(client).expect("a toplevel");
    let id = fixture.state().windows().focus().expect("the window");
    fixture
        .state_mut()
        .apply_effect(Apply::Wm(WmOp::Place(id, rest)));
    fixture.roundtrip(client).expect("a roundtrip");
    (id, toplevel)
}

/// A frame of a lifting mode over the output's shown windows `windows` (each `(id, its
/// content)`), as the user's Flip under the policy edit P would draw it: a veil (a GROUP of no
/// item at brightness 0.55), a card for each window (WINDOW) and each window in place at
/// `alphas` (WINDOWS_IN_PLACE).
fn lifting(
    fixture: &Fixture,
    windows: &[(WindowId, Rect<f64, OutputPhysical>)],
    alphas: Vec<f64>,
) -> Vec<Node> {
    let (w, h) = size(fixture);
    let cards = (windows.iter())
        .map(|&(_, c)| unit_onto(rect(c.left() + 10.0, c.top() + 10.0, c.width(), c.height())))
        .collect();
    let places = windows.iter().map(|&(_, c)| unit_onto(c)).collect();
    let items: Vec<_> = windows.iter().map(|&(id, c)| window_of(id, c)).collect();
    evaluate_on(
        (w, h),
        Source::ShownOutputWindows,
        vec![
            template(View::Group, false, 0),
            template(View::Window, true, 1),
            template(View::WindowsInPlace, true, 2),
        ],
        &[
            Look::once(unit_onto(rect(0.0, 0.0, w, h))).tint(0.55, 1.0),
            Look::each(cards),
            Look::each(places).alphas(alphas),
        ],
        &items,
    )
}

/// What the frame's preparation resolves when every card of `scene` has a picture (the seam of
/// K6's gate, D3: L2 resolves no thumbnails).
fn cards_pictured(scene: &SceneSnapshot) -> Resolved {
    let declared = scene.declared.as_ref().expect("the mode");
    let pictured = (declared.nodes.iter())
        .filter_map(|node| match &node.content {
            NodeContent::Thumbnails {
                windows,
                card: true,
                ..
            } => Some(windows.iter().map(|w| w.id.clone())),
            _ => None,
        })
        .flatten()
        .collect();
    Resolved {
        pictured,
        ..Resolved::default()
    }
}

/// The windows a GROUP node of `scene` shows from their thumbnails, with their alphas.
fn veiled(scene: &SceneSnapshot) -> Vec<(smithay::desktop::Window, f32)> {
    let declared = scene.declared.as_ref().expect("the mode");
    (declared.nodes.iter())
        .filter_map(|node| match &node.content {
            NodeContent::Thumbnails {
                windows,
                card: false,
                ..
            } => Some(windows.iter().map(|w| (w.window.clone(), w.alpha))),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The elements of `window` alone as its output draws it in `scene`.
fn drawn_alone(
    fixture: &Fixture,
    scene: SceneSnapshot,
    window: WindowId,
    output: OutputId,
) -> Vec<OutputElement<RecordingRenderer>> {
    let frame = fixture.state().output_frame(output).expect("the output");
    let of = fixture
        .state()
        .windows()
        .get(window)
        .expect("it")
        .window()
        .clone();
    let alone = SceneSnapshot {
        windows: (scene.windows.into_iter())
            .filter(|w| w.window == of)
            .collect(),
        ..SceneSnapshot::default()
    };
    crate::elements::scene::surface_elements(
        &mut RecordingRenderer::new(),
        &alone,
        &frame,
        &crate::elements::color::SceneColor::default(),
    )
    .elements
}

/// T-K6.3 (judgment-log 142.7; D7, D8, D9 of 142.1): two outputs, a lifting mode on the first
/// (a veil, a card per window, the windows in place at 0 and 0.3; it has WINDOW nodes, so its
/// cards' pictures come through the gate's seam): the window at 0 is drawn neither in place
/// (nothing of it, its popup neither, on a plane or on a mesh) nor under the veil (the GROUP node
/// shows no thumbnail of it); the one at 0.3 is drawn at 0.3 with its popup and veiled at 0.3,
/// the veil's element tinted and committed by it; the second output's window is whole. No
/// window goes in front (its mode has cards).
#[test]
fn a_lifted_window_is_drawn_neither_in_place_nor_under_the_veil() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let [first, second] = fixture.output_ids()[..] else {
        panic!("two outputs");
    };
    let (lifted, lifted_toplevel) =
        placed_toplevel(&mut fixture, &mut client, logical(100.0, 100.0, 64.0, 48.0));
    mapped_popup(
        &mut fixture,
        &mut client,
        lifted_toplevel,
        (10, 10),
        (30, 20),
    );
    let (dimmed, dimmed_toplevel) =
        placed_toplevel(&mut fixture, &mut client, logical(400.0, 300.0, 64.0, 48.0));
    mapped_popup(
        &mut fixture,
        &mut client,
        dimmed_toplevel,
        (10, 10),
        (30, 20),
    );
    let other = placed_window(
        &mut fixture,
        &mut client,
        logical(1400.0, 100.0, 64.0, 48.0),
    );
    let k = 1.5;
    let content = |x: f64, y: f64| rect(x * k, y * k, 64.0 * k, 48.0 * k);
    let windows = [
        (lifted, content(100.0, 100.0)),
        (dimmed, content(400.0, 300.0)),
    ];

    let nodes = lifting(&fixture, &windows, vec![0.0, 0.3]);
    let first_frame = draw(&mut fixture, Source::ShownOutputWindows, nodes);
    let resolved = cards_pictured(&first_frame);
    fixture
        .state_mut()
        .declared_thumbnails_resolved(first, resolved);
    let nodes = lifting(&fixture, &windows, vec![0.0, 0.3]);
    let mut scene = draw(&mut fixture, Source::ShownOutputWindows, nodes);
    assert_eq!(
        fixture.state().fx.in_place(),
        Some(&InPlace {
            alphas: [(lifted, 0.0), (dimmed, 0.3)].into(),
            front: None,
        })
    );
    let window_of = |fixture: &Fixture, id: WindowId| {
        fixture
            .state()
            .windows()
            .get(id)
            .expect("it")
            .window()
            .clone()
    };
    let veil = veiled(&scene);
    assert!(
        veil.iter().all(|(w, _)| *w != window_of(&fixture, lifted)),
        "D7: no thumbnail of the lifted window under the veil: {veil:?}"
    );
    assert!(
        veil.iter()
            .any(|(w, a)| *w == window_of(&fixture, dimmed) && *a == 0.3),
        "the dimmed one veiled at its alpha: {veil:?}"
    );

    // The veil's element of the dimmed window: tinted by its alpha too, and committed by it.
    let frame = fixture.state().output_frame(first).expect("the output");
    let key = ThumbnailKey(9371);
    let mut renderer = RecordingRenderer::new();
    renderer.add_thumbnail(key, (48, 36).into());
    let mut veil_at = |scene: &mut SceneSnapshot, alpha: f32| {
        let declared = scene.declared.as_mut().expect("the mode");
        let node = (declared.nodes.iter_mut())
            .find(|n| matches!(n.content, NodeContent::Thumbnails { card: false, .. }))
            .expect("the veil");
        let NodeContent::Thumbnails { windows, .. } = &mut node.content else {
            unreachable!()
        };
        for w in windows.iter_mut() {
            w.alpha = alpha;
            w.picture = Some(NodePicture::Thumbnail(SceneThumbnail {
                key,
                rest: logical(400.0, 300.0, 64.0, 48.0),
                revision: 1,
                decodes: Vec::new(),
                names: crate::capture::AllNames::default(),
            }));
        }
        let placed = output_elements(&mut renderer, scene, &frame, &mut OverlayCache::new())
            .expect("the elements");
        let planes: Vec<_> = (placed.elements.iter())
            .filter_map(|e| match e {
                OutputElement::Picture(plane) => {
                    Some((plane.effect().tint, plane.current_commit()))
                }
                _ => None,
            })
            .collect();
        let [plane] = planes.as_slice() else {
            panic!("one thumbnail under the veil: {planes:?}");
        };
        *plane
    };
    let (tint, commit) = veil_at(&mut scene, 0.3);
    let (b, a) = (0.55 * 0.3, 0.3);
    assert!(
        (tint.iter().zip([b, b, b, a])).all(|(t, w)| (t - w).abs() < 1e-6),
        "the veil's tint times the alpha in place: {tint:?}"
    );
    let (_, other_commit) = veil_at(&mut scene, 0.6);
    assert_ne!(
        other_commit, commit,
        "its commit follows the alpha in place"
    );

    let now = fixture.state().clock.now();
    let in_place = fixture.state_mut().scene_at(first, now);
    assert!(
        drawn_alone(&fixture, in_place, lifted, first).is_empty(),
        "nothing of the lifted window in place, its popup neither"
    );
    let mut squeezed = fixture.state_mut().scene_at(first, now);
    for w in &mut squeezed.windows {
        if let Some(visual) = w.visual.as_mut() {
            visual.squeeze = Some(crate::fx::Squeeze {
                into: logical(0.0, 0.0, 10.0, 10.0),
                t: 0.5,
            });
        }
    }
    assert!(
        drawn_alone(&fixture, squeezed, lifted, first).is_empty(),
        "D9: on a mesh neither"
    );
    let in_place = fixture.state_mut().scene_at(first, now);
    let popups: Vec<f32> = (drawn_alone(&fixture, in_place, dimmed, first).iter())
        .filter_map(|e| match e {
            OutputElement::Surface(s) => {
                Some(smithay::backend::renderer::element::Element::alpha(s))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        popups,
        [0.3],
        "the dimmed window's popup at its alpha in place"
    );
    let elsewhere = fixture.state_mut().scene_at(second, now);
    let other_window = window_of(&fixture, other);
    let others: Vec<bool> = (elsewhere.windows.iter())
        .filter(|w| w.window == other_window)
        .map(|w| w.visual.is_none())
        .collect();
    assert_eq!(others, [true], "the second output's window whole");
    drop(client);
}

/// T-K6.4 (judgment-log 142.7; D3 and D8 of 142.1): a window whose card the frame draws is not
/// hidden in place before its card has a picture: the first frame shows it whole, the frame
/// after its card's picture resolved hides it; a frame whose card has no picture after all
/// shows it whole in that frame's own scene (the frame's gate, after the preparation), and the
/// next frame keeps it whole until its card has one again. A mode without cards (the windows in
/// place alone: the fast switcher's) hides at once.
#[test]
fn a_window_stays_in_place_until_its_card_has_a_picture() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let output = fixture.output_id();
    let a = placed_window(&mut fixture, &mut client, logical(100.0, 100.0, 64.0, 48.0));
    let b = placed_window(&mut fixture, &mut client, logical(300.0, 100.0, 64.0, 48.0));
    let windows = [
        (a, rect(100.0, 100.0, 64.0, 48.0)),
        (b, rect(300.0, 100.0, 64.0, 48.0)),
    ];
    let (w, h) = size(&fixture);
    let alone = evaluate_on(
        (w, h),
        Source::ShownOutputWindows,
        vec![template(View::WindowsInPlace, true, 0)],
        &[Look::each(windows.iter().map(|&(_, c)| unit_onto(c)).collect()).alphas(vec![0.0, 1.0])],
        &windows.map(|(id, c)| window_of(id, c)),
    );
    let _ = draw(&mut fixture, Source::ShownOutputWindows, alone);
    assert_eq!(
        fixture.state().fx.in_place_alpha(a),
        0.0,
        "D8: no card, hidden at once"
    );
    close(&mut fixture);
    fixture.state_mut().fx_mut().set_in_place(None);

    let frame = |fixture: &mut Fixture| {
        let nodes = lifting(fixture, &windows, vec![0.0, 1.0]);
        draw(fixture, Source::ShownOutputWindows, nodes)
    };
    let first = frame(&mut fixture);
    assert_eq!(
        fixture.state().fx.in_place_alpha(a),
        1.0,
        "whole before its card has a picture"
    );
    fixture
        .state_mut()
        .declared_thumbnails_resolved(output, cards_pictured(&first));
    let _ = frame(&mut fixture);
    assert_eq!(
        fixture.state().fx.in_place_alpha(a),
        0.0,
        "hidden once it has"
    );

    // The frame's own gate: its card has no picture in this frame.
    let _ = frame(&mut fixture);
    let now = fixture.state().clock.now();
    let a_window = (fixture.state().windows().get(a))
        .expect("it")
        .window()
        .clone();
    let mut scene = fixture.state().scene_snapshot();
    scene.windows.retain(|sw| sw.window == a_window);
    let rest = fixture.state().windows().rect(a).expect("its rest");
    let visual = fixture.state_mut().drawn_visual(output, a, rest, now);
    scene.windows[0].visual = (!visual.is_identity()).then_some(visual);
    assert!(
        scene.windows[0]
            .visual
            .as_ref()
            .is_some_and(|v| v.alpha == 0.0),
        "hidden by the frame before's answer"
    );
    fixture
        .state_mut()
        .declared_thumbnails_resolved(output, Resolved::default());
    fixture
        .state_mut()
        .declared_pictures_gate(output, &mut scene, now);
    assert!(
        scene.windows[0].visual.is_none(),
        "whole in this frame's scene: {:?}",
        scene.windows[0].visual
    );
    assert_eq!(fixture.state().fx.in_place_alpha(a), 1.0);
    let next = frame(&mut fixture);
    assert_eq!(
        fixture.state().fx.in_place_alpha(a),
        1.0,
        "and at the next frame"
    );
    fixture
        .state_mut()
        .declared_thumbnails_resolved(output, cards_pictured(&next));
    let _ = frame(&mut fixture);
    assert_eq!(fixture.state().fx.in_place_alpha(a), 0.0, "hidden again");
    drop(client);
}

/// The element ids of `scene`'s cards (its WINDOW nodes' windows).
fn card_ids(scene: &SceneSnapshot) -> Vec<smithay::backend::renderer::element::Id> {
    cards_pictured(scene).pictured
}

/// T-K6.10 (judgment-log 142.10; the part-2 readers' M4 and N-A): a turn-back (the same open
/// at a new instance) keeps what its output drew of it: in the turned-back open's first frame
/// its lifted window stays hidden in place (its card's picture is still known) and its card
/// keeps its element id (and so its K4' choice), while the hits take the new instance; a new
/// open (another drawing) starts cold, its window whole until its card has a picture.
#[test]
fn a_turn_back_keeps_its_cards_pictures() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let output = fixture.output_id();
    let a = placed_window(&mut fixture, &mut client, logical(100.0, 100.0, 64.0, 48.0));
    let b = placed_window(&mut fixture, &mut client, logical(300.0, 100.0, 64.0, 48.0));
    let windows = [
        (a, rect(100.0, 100.0, 64.0, 48.0)),
        (b, rect(300.0, 100.0, 64.0, 48.0)),
    ];
    let frame = |fixture: &mut Fixture, drawing: u32, instance: u32| {
        let nodes = lifting(fixture, &windows, vec![0.0, 1.0]);
        draw_as(
            fixture,
            Source::ShownOutputWindows,
            nodes,
            drawing,
            instance,
        )
    };
    let first = frame(&mut fixture, 1, 1);
    fixture
        .state_mut()
        .declared_thumbnails_resolved(output, cards_pictured(&first));
    let lifted = frame(&mut fixture, 1, 1);
    assert_eq!(fixture.state().fx.in_place_alpha(a), 0.0, "lifted");
    fixture
        .state_mut()
        .declared_thumbnails_resolved(output, cards_pictured(&lifted));

    let back = frame(&mut fixture, 1, 2);
    assert_eq!(
        fixture.state().fx.in_place_alpha(a),
        0.0,
        "the turn-back's first frame keeps it lifted"
    );
    assert_eq!(
        card_ids(&back),
        card_ids(&lifted),
        "its cards keep their ids"
    );
    let hits = (fixture.state().declared_overview_hits(output)).expect("the hits");
    assert_eq!(hits.instance(), 2, "the hits are the new instance's");
    fixture
        .state_mut()
        .declared_thumbnails_resolved(output, cards_pictured(&back));

    let other = frame(&mut fixture, 3, 3);
    assert_eq!(
        fixture.state().fx.in_place_alpha(a),
        1.0,
        "a new open starts whole"
    );
    assert!(
        card_ids(&other)
            .iter()
            .all(|id| !card_ids(&back).contains(id)),
        "with new ids"
    );
    drop(client);
}

/// The windows whose cards in `scene` go first for their pictures (K6).
fn first_turns(scene: &SceneSnapshot) -> Vec<smithay::desktop::Window> {
    let declared = scene.declared.as_ref().expect("the mode");
    (declared.nodes.iter())
        .filter_map(|node| match &node.content {
            NodeContent::Thumbnails {
                windows,
                card: true,
                ..
            } => Some(windows.iter().filter(|w| w.hides_in_place)),
            _ => None,
        })
        .flatten()
        .map(|w| w.window.clone())
        .collect()
}

/// T-K6.5's bound (judgment-log 142.10; the part-2 reader's m1): a card whose window the mode
/// hides in place goes first for its picture only until it has one (the gate needs its first
/// picture alone); after that it takes its turns as every other card, so that windows that
/// change at every frame do not take the frame's turns from the others for ever.
#[test]
fn a_card_goes_first_only_until_it_has_its_picture() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let output = fixture.output_id();
    let a = placed_window(&mut fixture, &mut client, logical(100.0, 100.0, 64.0, 48.0));
    let b = placed_window(&mut fixture, &mut client, logical(300.0, 100.0, 64.0, 48.0));
    let windows = [
        (a, rect(100.0, 100.0, 64.0, 48.0)),
        (b, rect(300.0, 100.0, 64.0, 48.0)),
    ];
    let frame = |fixture: &mut Fixture| {
        let nodes = lifting(fixture, &windows, vec![0.0, 1.0]);
        draw(fixture, Source::ShownOutputWindows, nodes)
    };
    let first = frame(&mut fixture);
    let a_window = (fixture.state().windows().get(a))
        .expect("it")
        .window()
        .clone();
    assert_eq!(
        first_turns(&first),
        [a_window],
        "the hidden window's card first, the whole one's not"
    );
    fixture
        .state_mut()
        .declared_thumbnails_resolved(output, cards_pictured(&first));
    let next = frame(&mut fixture);
    assert_eq!(fixture.state().fx.in_place_alpha(a), 0.0, "lifted");
    assert_eq!(first_turns(&next), [], "first no more");
    drop(client);
}

/// T-K6.9 (judgment-log 142.7; D12 of 142.1): a change of the windows in place of the mode on
/// the first output asks for the next frame of that output alone, and records no damage (which
/// would have every output, and every capture, draw again).
#[test]
fn a_change_of_the_windows_in_place_asks_no_frame_of_another_output() {
    let mut fixture = Fixture::two_outputs().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let first = fixture.output_ids()[0];
    let a = placed_window(&mut fixture, &mut client, logical(100.0, 100.0, 64.0, 48.0));
    let b = placed_window(&mut fixture, &mut client, logical(300.0, 100.0, 64.0, 48.0));
    let content = rect(150.0, 150.0, 96.0, 72.0);
    let (w, h) = size(&fixture);
    let nodes = |alpha: f64| {
        evaluate_on(
            (w, h),
            Source::ShownOutputWindows,
            vec![template(View::WindowsInPlace, true, 0)],
            &[Look::each(vec![unit_onto(content); 2]).alphas(vec![alpha, 1.0])],
            &[window_of(a, content), window_of(b, content)],
        )
    };
    for alpha in [0.4, 0.2] {
        let _ = fixture.state_mut().take_redraw();
        let _ = draw(&mut fixture, Source::ShownOutputWindows, nodes(alpha));
        assert_eq!(fixture.state().fx.in_place_alpha(a), alpha);
        let asked = fixture.state_mut().take_redraw();
        assert_eq!(asked.iteration_damage(), None, "{alpha}: no damage");
        assert_eq!(
            asked.animating.into_iter().collect::<Vec<_>>(),
            [first],
            "{alpha}: the mode's output alone"
        );
    }
    drop(client);
}

/// A thumbnail cut at its node's clip follows where its window rests: a window wider than the
/// output moved across it (its content and the node as they were) keeps the same part on the
/// output but samples another part of its thumbnail, and its element's commit changes with it
/// (its geometry does not, so nothing else would damage it).
#[test]
fn a_cut_thumbnail_follows_its_window() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let output = fixture.output_id();
    let frame = fixture.state().output_frame(output).expect("the output");
    let area = frame.logical_rect().to_f64();
    let wide = area.width() + 200.0;
    let id = placed_window(
        &mut fixture,
        &mut client,
        logical(-100.0, 100.0, wide, 48.0),
    );
    two_groups(&mut fixture, &[id]);
    let (w, h) = size(&fixture);
    let nodes = two_tiles(&fixture, unit_onto(rect(0.0, 0.0, w, h)));
    let mut scene = draw(&mut fixture, Source::GroupGrid, nodes);
    let key = ThumbnailKey(9370);
    let mut renderer = RecordingRenderer::new();
    renderer.add_thumbnail(key, (64, 8).into());
    let mut plane_at = |scene: &mut crate::elements::scene::SceneSnapshot, x: f64| {
        let declared = scene.declared.as_mut().expect("the declared mode's scene");
        let NodeContent::Thumbnails { windows, .. } = &mut declared.nodes[0].content else {
            panic!("group 1 from thumbnails");
        };
        windows[0].picture = Some(NodePicture::Thumbnail(SceneThumbnail {
            key,
            rest: logical(area.left() + x, area.top() + 100.0, wide, 48.0),
            revision: 1,
            decodes: Vec::new(),
            names: crate::capture::AllNames::default(),
        }));
        let placed = output_elements(&mut renderer, scene, &frame, &mut OverlayCache::new())
            .expect("the elements");
        let planes: Vec<_> = (placed.elements.iter())
            .filter_map(|e| match e {
                OutputElement::Picture(plane) => Some((
                    plane.effect().area.rect,
                    plane.src(),
                    plane.current_commit(),
                )),
                _ => None,
            })
            .collect();
        let [plane] = planes.as_slice() else {
            panic!("one thumbnail: {planes:?}");
        };
        *plane
    };
    let (part, src, commit) = plane_at(&mut scene, -100.0);
    let (moved_part, moved_src, moved_commit) = plane_at(&mut scene, -120.0);
    assert_eq!(moved_part, part, "the same part of the output");
    assert_ne!(moved_src, src, "another part of the thumbnail");
    assert_ne!(moved_commit, commit, "its commit follows what it samples");
    drop(client);
}

/// F3-3 of the m8 R2 review: at a fractional scale a WINDOW node's card is cut where its
/// picture shows its window, not where its item lies unsnapped. At 1.5, a window whose
/// geometry starts 1 logical px into its surface rests at (20, 20): its surface tree's origin
/// (19, 19) snaps to 29 physical px and its geometry lies 2 px into its layers (-1.5 rounded
/// away from zero), so its picture shows its 93 × 69 px geometry from (31, 31) on. Its item,
/// unsnapped at 30, would cut the picture's last column and row and show a gap before its
/// first. The hits keep the item's rectangle (J-10799).
#[test]
fn a_cards_clip_is_where_its_picture_shows_its_window() {
    use koke_geom::{OutputFrame, Scale120, Transform};

    use crate::testkit::client::ShmContents;

    let mut fixture = Fixture::new().expect("a fixture");
    fixture.change_output(
        OutputFrame::new(
            Point::new(0, 0),
            Size::new(960, 600).expect("a size"),
            Scale120::from_wire(180).expect("a scale"),
            Transform::Normal,
        )
        .expect("an output frame"),
    );
    let mut client = fixture.connect().expect("a client");
    let output = fixture.output_id();
    fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |c, t| {
            c.set_window_geometry(t, [1, 1, 62, 46])
        })
        .expect("a mapped toplevel");
    let id = fixture.state().windows().focus().expect("the window");
    fixture
        .state_mut()
        .apply_effect(Apply::Wm(WmOp::Place(id, logical(20.0, 20.0, 62.0, 46.0))));
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (w, h) = size(&fixture);
    let item = rect(30.0, 30.0, 93.0, 69.0);
    let nodes = evaluate_on(
        (w, h),
        Source::ShownOutputWindows,
        vec![template(View::Window, true, 0)],
        &[Look::once(unit_onto(item))],
        &[window_of(id, item)],
    );
    let scene = draw(&mut fixture, Source::ShownOutputWindows, nodes);
    let declared = scene.declared.expect("the mode's scene");
    let [card] = declared.nodes.as_slice() else {
        panic!("one card: {:?}", declared.nodes.len());
    };
    assert!(matches!(
        card.content,
        NodeContent::Thumbnails { card: true, .. }
    ));
    assert_eq!(
        card.clip,
        rect(31.0, 31.0, 93.0, 69.0),
        "cut where its picture shows its window"
    );
    let hits = (fixture.state())
        .declared_overview_hits(output)
        .expect("the hits");
    assert!(
        hits.frame().hit(Point::new(30.5, 30.5)).is_some(),
        "hit on its item's rectangle"
    );
    drop(client);
}

/// The black of a face (the cube's path) is drawn at its node's alpha, and its element's
/// commit follows that alpha: a face fading at a still map is drawn anew each frame, not left
/// where nothing else damages it at the alpha its first frame had.
#[test]
fn a_faces_black_follows_its_alpha() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (w, h) = size(&fixture);
    let output_rect = rect(0.0, 0.0, w, h);
    let half = unit_onto(rect(0.0, 0.0, w / 2.0, h / 2.0));
    let output = fixture.output_id();
    let frame = fixture.state().output_frame(output).expect("the output");
    let black = |fixture: &mut Fixture, alpha: f64| {
        let nodes = evaluate_on(
            (w, h),
            Source::GroupRow,
            vec![template(View::Group, true, 0)],
            &[Look::each(vec![half]).tint(1.0, alpha)],
            &[group(1, output_rect)],
        );
        let scene = draw(fixture, Source::GroupRow, nodes);
        let mut renderer = RecordingRenderer::new();
        let placed = output_elements(&mut renderer, &scene, &frame, &mut OverlayCache::new())
            .expect("the elements");
        let fills: Vec<_> = (placed.elements.iter())
            .filter_map(|e| match e {
                OutputElement::Shape(s) => match s.shape() {
                    SdfShape::Fill { color, .. } if color.r() == 0.0 && color.b() == 0.0 => {
                        Some((s.id().clone(), s.current_commit(), color.a()))
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let [fill] = fills.as_slice() else {
            panic!("one black: {fills:?}");
        };
        fill.clone()
    };
    let (id, opaque, a) = black(&mut fixture, 1.0);
    assert_eq!(a, 1.0);
    let (again, faded, a) = black(&mut fixture, 0.5);
    assert_eq!(again, id, "the same face's black");
    assert_eq!(a, 0.5);
    assert_ne!(faded, opaque, "its commit follows its alpha");
}

/// The fixture's heavy effects kept with trial markers in a directory of their own, which the
/// caller keeps.
fn with_markers(fixture: &mut Fixture) -> TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    fixture.state_mut().start_effects(Trials::open(TrialPlace {
        state: Some(dir.path()),
        bypass: false,
        build: BuildId::of("a1b2c3d4e5f6-000000000000-111111111111", || {
            Err(std::io::ErrorKind::NotFound.into())
        }),
    }));
    dir
}

fn trial(fixture: &Fixture, effect: Effect) -> TrialState {
    (fixture.state().effects().status().iter())
        .find(|s| s.effect == effect)
        .map(|s| s.trial)
        .expect("the effect's status")
}

/// J-5383, J-5498, CX2-9: a mode opens only when each of its paths' trial and budget admit it,
/// each writing its own marker (today's names); a mixed mode needs all of them, and one
/// refused path writes no other's marker. A mode of the windows in place alone uses none.
/// Without the markers no path is admitted.
#[test]
fn a_mode_opens_only_through_all_its_paths() {
    let mut fixture = Fixture::new().expect("a fixture");
    let now = fixture.state().clock.now();
    let off = fixture
        .state_mut()
        .admit_overview_paths(&BTreeSet::from([DrawPath::Expo]), now);
    assert_eq!(off, Admission::Refused(DrawPath::Expo), "markers off");
    assert_eq!(
        fixture
            .state_mut()
            .admit_overview_paths(&BTreeSet::new(), now),
        Admission::Admitted
    );

    let _dir = with_markers(&mut fixture);
    let cube = BTreeSet::from([DrawPath::Cube]);
    assert_eq!(
        fixture.state_mut().admit_overview_paths(&cube, now),
        Admission::Admitted
    );
    assert_eq!(trial(&fixture, Effect::Cube), TrialState::Trying);
    fixture.state_mut().effects_device_lost();
    assert_eq!(trial(&fixture, Effect::Cube), TrialState::Quarantined);

    let mixed = BTreeSet::from([DrawPath::Expo, DrawPath::Cube]);
    assert_eq!(
        fixture.state_mut().admit_overview_paths(&mixed, now),
        Admission::Refused(DrawPath::Cube)
    );
    assert_eq!(
        trial(&fixture, Effect::Expo),
        TrialState::Untried,
        "no other path's marker"
    );
    let thumbnails = BTreeSet::from([DrawPath::Expo, DrawPath::Switcher]);
    assert_eq!(
        fixture.state_mut().admit_overview_paths(&thumbnails, now),
        Admission::Admitted
    );
    assert_eq!(trial(&fixture, Effect::Expo), TrialState::Trying);
    assert_eq!(trial(&fixture, Effect::Switcher), TrialState::Trying);
}

/// The frame drew with its paths: each uses its trial; the thumbnails it drew ran their Layer
/// and MipGen passes for its thumbnail paths (their budgets), not the cube's (a large card's
/// layer drawn alone: [`a_cards_layer_drawn_alone_is_the_switchers_layer_pass`]); while some
/// wait, the output needs frames.
#[test]
fn the_thumbnails_passes_are_the_thumbnail_paths() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (w, h) = size(&fixture);
    let output_rect = rect(0.0, 0.0, w, h);
    let full = unit_onto(output_rect);
    let nodes = evaluate_on(
        (w, h),
        Source::GroupRow,
        vec![template(View::Group, true, 0)],
        &[Look::each(vec![full])],
        &[group(1, output_rect)],
    );
    let output = fixture.output_id();
    let _ = draw(&mut fixture, Source::GroupRow, nodes);
    fixture.state_mut().declared_thumbnails_resolved(
        output,
        Resolved {
            drew: true,
            drew_layers: false,
            pending: false,
            pictured: Vec::new(),
        },
    );
    let used = fixture
        .state_mut()
        .effect_uses
        .submitted(output, GpuPoint::new(1), &[]);
    assert_eq!(used.effects.into_iter().collect::<Vec<_>>(), [Effect::Cube]);
    assert_eq!(
        fixture
            .state_mut()
            .effect_uses
            .take(output, GpuPoint::new(1))
            .passes,
        PassEffects::default(),
        "a face draws no thumbnail"
    );

    let nodes = two_tiles(&fixture, full);
    let _ = draw(&mut fixture, Source::GroupGrid, nodes);
    fixture.state_mut().declared_thumbnails_resolved(
        output,
        Resolved {
            drew: true,
            drew_layers: false,
            pending: true,
            pictured: Vec::new(),
        },
    );
    assert!(fixture.state().declared_draw_needs_frame(output));
    let used = fixture
        .state_mut()
        .effect_uses
        .submitted(output, GpuPoint::new(2), &[]);
    assert_eq!(used.effects.into_iter().collect::<Vec<_>>(), [Effect::Expo]);
    assert_eq!(
        fixture
            .state_mut()
            .effect_uses
            .take(output, GpuPoint::new(2))
            .passes,
        PassEffects::default()
            .with(PassKind::Layer, Effect::Expo)
            .with(PassKind::MipGen, Effect::Expo)
    );
}

/// A large card's layer drawn alone (K4', D10 (c) of judgment-log 142.1) runs its Layer pass
/// and no mips, and only the switcher's cards draw one (F3-6 of the m8 R2 review): in a frame of
/// a GROUP tile (the expo's path) and a WINDOW card (the switcher's), a round that drew layers
/// alone is the switcher's Layer pass, not the expo's; one that drew thumbnails is both paths'
/// Layer and MipGen passes.
#[test]
fn a_cards_layer_drawn_alone_is_the_switchers_layer_pass() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let output = fixture.output_id();
    let a = placed_window(&mut fixture, &mut client, logical(100.0, 100.0, 64.0, 48.0));
    let windows = [(a, rect(100.0, 100.0, 64.0, 48.0))];
    let round = |fixture: &mut Fixture, resolved: Resolved, at: u64| {
        let nodes = lifting(fixture, &windows, vec![1.0]);
        let _ = draw(fixture, Source::ShownOutputWindows, nodes);
        fixture
            .state_mut()
            .declared_thumbnails_resolved(output, resolved);
        let used = (fixture.state_mut().effect_uses).submitted(output, GpuPoint::new(at), &[]);
        let passes = (fixture.state_mut().effect_uses)
            .take(output, GpuPoint::new(at))
            .passes;
        (used.effects.into_iter().collect::<BTreeSet<_>>(), passes)
    };
    let (paths, passes) = round(
        &mut fixture,
        Resolved {
            drew: false,
            drew_layers: true,
            pending: false,
            pictured: Vec::new(),
        },
        1,
    );
    assert_eq!(
        paths,
        BTreeSet::from([Effect::Expo, Effect::Switcher]),
        "a tile and a card"
    );
    assert_eq!(
        passes,
        PassEffects::default().with(PassKind::Layer, Effect::Switcher),
        "a card's layer alone: the switcher's Layer pass"
    );
    let (_, passes) = round(
        &mut fixture,
        Resolved {
            drew: true,
            drew_layers: true,
            pending: false,
            pictured: Vec::new(),
        },
        2,
    );
    assert_eq!(
        passes,
        PassEffects::default()
            .with(PassKind::Layer, Effect::Expo)
            .with(PassKind::Layer, Effect::Switcher)
            .with(PassKind::MipGen, Effect::Expo)
            .with(PassKind::MipGen, Effect::Switcher),
        "thumbnails drawn: both paths' passes"
    );
    drop(client);
}

/// F3-5 of the m8 R2 review: a drawing that stays open while windows come and go keeps the ids
/// of what it shows alone. Of 300 windows, each mapped, shown by its card and the veil, then
/// closed (one open, one drawing), the drawing holds at most the veil's and one card's
/// namespaces and two thumbnails' ids at every frame, and each new card takes the namespace the
/// card before left.
#[test]
fn a_drawing_keeps_the_ids_of_what_it_shows_alone() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let output = fixture.output_id();
    let place = rect(100.0, 100.0, 64.0, 48.0);
    let mut most = (0, 0);
    let mut card_parts = BTreeSet::new();
    for _ in 0..300 {
        let (id, toplevel) =
            placed_toplevel(&mut fixture, &mut client, logical(100.0, 100.0, 64.0, 48.0));
        let nodes = lifting(&fixture, &[(id, place)], vec![1.0]);
        let scene = draw(&mut fixture, Source::ShownOutputWindows, nodes);
        let declared = scene.declared.as_ref().expect("the mode");
        card_parts.extend(
            (declared.nodes.iter()).filter_map(|node| match &node.content {
                NodeContent::Thumbnails { card: true, .. } => Some(node.part),
                _ => None,
            }),
        );
        let held = (fixture.state().declared_ids_held(output)).expect("the drawing");
        most = (most.0.max(held.0), most.1.max(held.1));

        client.destroy_toplevel(toplevel).expect("closed");
        fixture.roundtrip(&mut client).expect("a roundtrip");
        let nodes = lifting(&fixture, &[], Vec::new());
        let _ = draw(&mut fixture, Source::ShownOutputWindows, nodes);
        let held = (fixture.state().declared_ids_held(output)).expect("the drawing");
        most = (most.0.max(held.0), most.1.max(held.1));
    }
    assert_eq!(
        most,
        (2, 2),
        "the most namespaces and thumbnails' ids the drawing held"
    );
    assert_eq!(
        card_parts.len(),
        1,
        "one namespace for every card: {card_parts:?}"
    );
    drop(client);
}

/// ADR-021, ADR-027 decision 9: a device loss drops what was drawn of the open mode (INPUT
/// ends it with `End::Rebuilt`; the thumbnails went with the renderer's generation).
#[test]
fn a_device_loss_drops_what_was_drawn() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (w, h) = size(&fixture);
    let nodes = two_tiles(&fixture, unit_onto(rect(0.0, 0.0, w / 2.0, h / 2.0)));
    let output: OutputId = fixture.output_id();
    let _ = draw(&mut fixture, Source::GroupGrid, nodes);
    assert!(fixture.state().declared_overview_hits(output).is_some());
    fixture.state_mut().effects_device_lost();
    assert!(fixture.state().declared_overview_hits(output).is_none());
    assert!(!fixture.state().declared_draw_needs_frame(output));
}

/// F2b-a-1 of the m8 R2 review (J-10881): the offscreen pool gave back images an overview's
/// pictures waited for: the output that shows a declared mode is asked for its next frame, as
/// one that animates; with no mode shown, no output is.
#[test]
fn the_pools_images_back_ask_the_overviews_output_for_a_frame() {
    let mut fixture = Fixture::new().expect("a fixture");
    let (w, h) = size(&fixture);
    let output = fixture.output_id();
    let _ = fixture.state_mut().take_redraw();
    fixture.state_mut().redraw_overviews();
    assert_eq!(
        fixture.state_mut().take_redraw().animating,
        BTreeSet::new(),
        "no mode shows"
    );
    let nodes = two_tiles(&fixture, unit_onto(rect(0.0, 0.0, w / 2.0, h / 2.0)));
    let _ = draw(&mut fixture, Source::GroupGrid, nodes);
    let _ = fixture.state_mut().take_redraw();
    fixture.state_mut().redraw_overviews();
    assert_eq!(
        fixture.state_mut().take_redraw().animating,
        BTreeSet::from([output]),
        "the mode's output"
    );
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! A window layer's revision count follows its revision (judgment-log 146.1: by its `Hash`, no
//! longer its Debug text).

use std::rc::Rc;

use smithay::backend::renderer::utils::CommitCounter;

use super::revision_count;
use crate::elements::commit::oracle::{
    Moved, assert_commits_like, moved_fields, neighbourhood, old_debug_commit,
};
use crate::vk_smithay::layer_store::LayerRevision;

impl Moved for LayerRevision {
    fn sample() -> Self {
        LayerRevision {
            content: 3,
            geometry: ((640, 480), 120),
            composition: 9,
            device: 1,
        }
    }

    fn moved(&self) -> Vec<Self> {
        moved_fields!(
            self,
            LayerRevision {
                content,
                geometry,
                composition,
                device
            }
        )
    }
}

#[test]
fn a_layers_revision_count_changes_exactly_when_its_revision_does() {
    let base = LayerRevision::sample();
    for moved in base.moved() {
        assert_ne!(revision_count(&moved), revision_count(&base), "{moved:?}");
    }
    assert_commits_like(
        &neighbourhood(&base),
        |revision| CommitCounter::from(revision_count(revision) as usize),
        old_debug_commit,
    );
}

/// A fixture's one mapped window in the scene of its output, its client's corners rounded and
/// drawn by fx as `visual` (from the identity at its frame) makes it, under a user's shader of
/// `vertex`'s kind the app resolved.
fn shaded_scene(
    fixture: &mut crate::testkit::fixture::Fixture,
    vertex: koke_render::UserVertex,
    visual: impl FnOnce(crate::fx::VisualState) -> crate::fx::VisualState,
) -> crate::elements::scene::SceneSnapshot {
    use koke_geom::{Rect, Size};
    use koke_render::UserDrawKey;
    use koke_render::ops::UserValues;

    use crate::elements::effect::Radii;
    use crate::elements::scene::{SceneDecoration, SceneUi};
    use crate::fx::{ShaderDrawn, ShaderLook, VisualState};

    let output = fixture.output_id();
    let id = fixture.state().windows().focus().expect("the window");
    let state = fixture.state_mut();
    let now = koke_time::Clock::now(&state.clock);
    let mut scene = state.scene_at(output, now);
    let w = &mut scene.windows[0];
    w.decoration = Some(SceneDecoration {
        ui: SceneUi {
            client_radii: Radii([0.0, 0.0, 8.0, 8.0]),
            ..SceneUi::of(id)
        },
    });
    let size = w.window.geometry().size;
    let rest = Rect::new(
        w.loc,
        Size::new(f64::from(size.w), f64::from(size.h)).expect("a size"),
    )
    .expect("a rect");
    w.visual = Some(visual(VisualState {
        shader: Some(ShaderLook {
            key: [9; 32],
            effect: 1,
            values: Vec::new(),
            time: 0.25,
            second: None,
            drawn: Some(ShaderDrawn {
                pipeline: UserDrawKey {
                    shader: [9; 32],
                    vertex,
                },
                values: UserValues::packed(&[], &[], vertex).expect("no values"),
            }),
        }),
        ..VisualState::identity(rest)
    }));
    scene
}

/// UB4-2: a rounded window a user's shader draws (the app resolved its look's pipeline) wants
/// its layer even of one plain surface, and that layer is not its raw client (whose corners a
/// fragment that does not read the radii would show) but its client through its corners
/// without its popups ([`super::LayerRoot::ShadedClient`]).
#[test]
fn a_rounded_window_a_users_shader_draws_samples_its_client_through_its_corners() {
    use koke_geom::Scale120;
    use koke_render::UserVertex;

    use super::{LayerRoot, Slot, wanted_layers};
    use crate::app::color::planned_colors;
    use crate::testkit::fixture::Fixture;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let scene = shaded_scene(&mut fixture, UserVertex::Plane, |v| v);
    let wanted = wanted_layers(&scene, &planned_colors(), Scale120::ONE);
    let root = Slot::Window(0).root(&scene);
    assert!(
        wanted == [Slot::Window(0)] && matches!(root, Some((LayerRoot::ShadedClient(_), _))),
        "its layer, of one plain surface ({wanted:?}), its client through its corners ({root:?})"
    );
}

/// W7C-R3-9: the layer a user's shader samples through a rounded window's corners is asked
/// for only when the shader draws its client on a plane, as the frame draws it
/// (`SceneWindow::shaded_on_a_plane`): a window fx draws on a mesh (squeezing, under a mesh's
/// shader or a plane's) or does not draw (at an alpha of 0) asks none, and its layer, if it
/// wants one for another reason, is its raw client.
#[test]
fn a_rounded_window_no_users_shader_draws_on_a_plane_asks_no_shaded_layer() {
    use koke_geom::{Rect, Scale120, Size};
    use koke_render::UserVertex;

    use super::{LayerRoot, Slot, wanted_layers};
    use crate::app::color::planned_colors;
    use crate::fx::Squeeze;
    use crate::testkit::fixture::Fixture;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let squeezed = |v: crate::fx::VisualState| crate::fx::VisualState {
        squeeze: Some(Squeeze {
            into: Rect::new(v.rest.origin(), Size::new(8.0, 8.0).expect("a size"))
                .expect("a target"),
            t: 0.5,
        }),
        ..v
    };
    let unseen = |v: crate::fx::VisualState| crate::fx::VisualState { alpha: 0.0, ..v };
    type Look = dyn Fn(crate::fx::VisualState) -> crate::fx::VisualState;
    let cases: [(&str, UserVertex, &Look); 3] = [
        (
            "squeezed under a mesh's shader",
            UserVertex::Mesh,
            &squeezed,
        ),
        (
            "squeezed under a plane's shader",
            UserVertex::Plane,
            &squeezed,
        ),
        ("at an alpha of 0", UserVertex::Plane, &unseen),
    ];
    for (case, vertex, visual) in cases {
        let scene = shaded_scene(&mut fixture, vertex, visual);
        let wanted = wanted_layers(&scene, &planned_colors(), Scale120::ONE);
        let root = Slot::Window(0).root(&scene);
        assert!(
            wanted.is_empty() && matches!(root, Some((LayerRoot::Client(_), _))),
            "{case}: no layer ({wanted:?}), its raw client if any ({root:?})"
        );
        assert!(!scene.windows[0].shaded_on_a_plane(), "{case}");
    }
}

/// W8-R3#7: a window that cross-fades is drawn by its crossfade's plane, which the user's
/// shader of a plane shades whatever mesh or squeeze its look has (`elements::scene`'s
/// crossfade path); so a squeezed rounded window's crossfade takes its new contents through its
/// corners (`LayerRoot::ShadedClient`, by `SceneWindow::shaded_crossfade`), while the same look
/// without a crossfade, drawn on a mesh, asks for its raw client. Without a shader of a plane,
/// or at an alpha of 0 (no plane is drawn), the crossfade takes its raw client too.
#[test]
fn a_squeeze_with_a_crossfade_takes_the_shaded_layer() {
    use koke_geom::{Rect, Size};
    use koke_render::UserVertex;
    use smithay::backend::renderer::element::Id;
    use smithay::utils::Rectangle;

    use super::{LayerRoot, Slot};
    use crate::elements::effect::SnapshotKey;
    use crate::elements::scene::{SceneCrossfade, SceneSample, SceneSnapshot};
    use crate::fx::{Squeeze, VisualState};
    use crate::testkit::fixture::Fixture;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let squeezed = |v: VisualState| VisualState {
        squeeze: Some(Squeeze {
            into: Rect::new(v.rest.origin(), Size::new(8.0, 8.0).expect("a size"))
                .expect("a target"),
            t: 0.5,
        }),
        ..v
    };
    let crossfading = |scene: &mut SceneSnapshot| {
        scene.windows[0].crossfade = Some(SceneCrossfade {
            old: SceneSample {
                key: SnapshotKey(9301),
                src: Rectangle::from_size((64.0, 48.0).into()),
                revision: 0,
                decodes: Vec::new(),
            },
            new: None,
            id: Id::new(),
            t: 0.5,
            old_clip: None,
        });
    };

    let mut scene = shaded_scene(&mut fixture, UserVertex::Plane, squeezed);
    let root = Slot::Window(0).root(&scene);
    assert!(
        !scene.windows[0].shaded_crossfade() && matches!(root, Some((LayerRoot::Client(_), _))),
        "squeezed without a crossfade: its raw client ({root:?})"
    );
    crossfading(&mut scene);
    assert!(
        scene.windows[0].shaded_crossfade(),
        "squeezed with a crossfade under a plane's shader: its client through its corners"
    );

    let unshaded = |v: VisualState| VisualState {
        shader: None,
        ..squeezed(v)
    };
    let unseen = |v: VisualState| VisualState {
        alpha: 0.0,
        ..squeezed(v)
    };
    let mut raw = |case: &str, vertex, visual: &dyn Fn(VisualState) -> VisualState| {
        let mut scene = shaded_scene(&mut fixture, vertex, visual);
        crossfading(&mut scene);
        assert!(
            !scene.windows[0].shaded_crossfade(),
            "{case}: the crossfade takes its raw client"
        );
    };
    raw("no shader", UserVertex::Plane, &unshaded);
    raw("a mesh's shader", UserVertex::Mesh, &squeezed);
    raw("at an alpha of 0", UserVertex::Plane, &unseen);
}

/// F2b-a-3 of the m8 R2 review: a layer kept at an earlier revision (a large card's while it
/// waits for its turn, or once it stood down) comes back with the decodes it was drawn with,
/// not the surfaces' now: a PQ window that dropped its description shows its old PQ pixels
/// adapted as PQ. The current one comes back with the decodes now; one of another size is not
/// kept for it (J-10858). So it does with the names its contents went by (ADR-045).
#[test]
fn a_layer_kept_at_an_earlier_revision_keeps_the_decodes_it_was_drawn_with() {
    use koke_color::{NamedPrimaries, Tf};

    use super::{Keeping, Stored, kept_image};
    use crate::capture::Names;
    use crate::elements::commit::oracle::decode;
    use crate::vk_smithay::layer_store::LayerStore;

    let called = |title: &str| {
        vec![Rc::new(Names {
            app_id: "org.example.Browser".to_owned(),
            title: title.to_owned(),
        })]
    };
    let now = || (Vec::new(), called("News"));
    let pq = decode(Tf::St2084Pq, NamedPrimaries::Bt2020, None);
    let revision = |content| LayerRevision {
        content,
        geometry: ((64, 48), 120),
        composition: 0,
        device: 1,
    };
    let mut store = LayerStore::<&str, Stored<&str>, u32>::default();
    let drawn = Stored {
        image: "pq pixels",
        decodes: vec![pq],
        names: called("My Bank"),
    };
    store.drawing("w", drawn, revision(1), 7);
    for keeping in [Keeping::Keep, Keeping::Peek] {
        let (stored, shows) = kept_image(&mut store, &"w", &revision(2), now(), keeping)
            .expect("an earlier revision of the same size");
        assert_eq!(
            (stored.image, stored.decodes, shows),
            ("pq pixels", vec![pq], revision(1)),
            "{keeping:?}: as it was drawn"
        );
        assert_eq!(stored.names, called("My Bank"), "{keeping:?}");
    }
    let (stored, shows) =
        kept_image(&mut store, &"w", &revision(1), now(), Keeping::Keep).expect("current");
    assert_eq!(
        (stored.decodes, shows),
        (Vec::new(), revision(1)),
        "the current one with the decodes now"
    );
    assert_eq!(stored.names, called("News"));
    let resized = LayerRevision {
        geometry: ((64, 49), 120),
        ..revision(2)
    };
    assert!(
        kept_image(&mut store, &"w", &resized, now(), Keeping::Keep).is_none(),
        "another size"
    );
}

/// F2b-a-2 of the m8 R2 review (its CPU half; the thumbnail that rests by it is a GPU test's):
/// a client that moves its geometry's origin within its surface without a new buffer leaves
/// what the window's raw layer shows, and so its revision, as it was, and moves the geometry
/// the layer is observed with: a thumbnail kept at that revision rests by the geometry now
/// (`WindowLayers::revision` gives it), not by the one it was drawn with.
#[test]
fn an_origin_moved_alone_keeps_the_raw_layers_revision_and_moves_its_geometry() {
    use koke_geom::Scale120;
    use smithay::utils::{Physical, Point};

    use super::{LayerRoot, WindowLayers};
    use crate::testkit::client::ShmContents;
    use crate::testkit::fixture::Fixture;
    use crate::testkit::recording::RecordingRenderer;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |c, t| {
            c.set_window_geometry(t, [4, 4, 56, 40])
        })
        .expect("a mapped toplevel");
    let id = fixture.state().windows().focus().expect("the window");
    let window = (fixture.state().windows().get(id))
        .expect("the window")
        .window()
        .clone();
    let root = LayerRoot::Window(window);
    let mut renderer = RecordingRenderer::new();
    let mut layers = WindowLayers::default();
    let before = layers
        .observe(&mut renderer, 1, &root, Scale120::ONE)
        .expect("what the layer shows");

    client
        .set_window_geometry(toplevel, [0, 0, 56, 40])
        .expect("a geometry");
    client.commit(toplevel).expect("a commit without a buffer");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let after = layers
        .observe(&mut renderer, 1, &root, Scale120::ONE)
        .expect("what the layer shows");
    assert_eq!(after.revision, before.revision, "the same pixels");
    assert_eq!(
        (before.geometry.loc, after.geometry.loc),
        (Point::<i32, Physical>::from((4, 4)), (0, 0).into()),
        "its geometry moved"
    );
}

/// UB4-3 of the m8 UB review (with F2b-b-3 and J-11567): a window's layer makes its surfaces at
/// the tree's origin and moves them by whole px, so a subsurface at a negative half pixel lies
/// a pixel apart there from where the window's surfaces lie drawn as they are (Smithay rounds
/// halves away from zero). What the window surely covers (the hole the glass behind it leaves)
/// holds either way: at 1.5, its opaque subsurface at logical x in [-5, -3) is in the client's
/// layer at [10, 13) and drawn as it is at [11, 14) (the tree's origin at x = 18): the hole is
/// [11, 13), not the column the layer leaves bare.
#[test]
fn what_a_window_surely_covers_holds_where_its_layer_places_its_surfaces_too() {
    use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};
    use smithay::backend::renderer::element::Element;
    use smithay::utils::Rectangle;

    use super::{LayerRoot, WindowLayers};
    use crate::app::color::planned_colors;
    use crate::elements::effect::Radii;
    use crate::elements::layer::client_layer_elements;
    use crate::elements::scene::{SceneDecoration, SceneUi, SceneWindow};
    use crate::geom_bridge::render_scale_to_smithay;
    use crate::testkit::client::ShmContents;
    use crate::testkit::fixture::Fixture;
    use crate::testkit::recording::RecordingRenderer;

    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let top = fixture
        .map_toplevel_with(&mut client, ShmContents::Zero, |c, t| {
            c.set_window_geometry(t, [-10, 0, 74, 48])
        })
        .expect("a mapped toplevel");
    // A clear subsurface the geometry reaches to on the left, and the opaque one.
    let room = client
        .create_subsurface(top, (-10, 0))
        .expect("a subsurface");
    client
        .attach_subsurface_shm(room, ShmContents::Zero)
        .expect("its buffer");
    let opaque = client
        .create_subsurface(top, (-5, 10))
        .expect("a subsurface");
    client
        .set_opaque_region(opaque, [0, 0, 2, 4], &[])
        .expect("its opaque region");
    client
        .attach_subsurface_shm(
            opaque,
            ShmContents::White {
                width: 2,
                height: 4,
            },
        )
        .expect("its buffer");
    client.commit(top).expect("a commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    let (id, record) = fixture.state().windows().iter().next().expect("one window");
    let window = record.window().clone();
    assert_eq!(
        window.geometry(),
        Rectangle::new((-10, 0).into(), (74, 48).into()),
        "its geometry reaches its subsurfaces"
    );
    let scale = Scale120::from_wire(180).expect("1.5");
    let out = OutputFrame::new(
        Point::new(0, 0),
        Size::new(640, 480).expect("a size"),
        scale,
        Transform::Normal,
    )
    .expect("an output");
    let w = SceneWindow {
        window: window.clone(),
        loc: Point::new(2.0, 20.0),
        decoration: Some(SceneDecoration {
            ui: SceneUi {
                client_radii: Radii([0.0, 0.0, 8.0, 8.0]),
                ..SceneUi::of(id)
            },
        }),
        visual: None,
        layer: None,
        crossfade: None,
    };
    let tree = w.tree_origin(&out).expect("placed");
    let s = render_scale_to_smithay(scale);
    let mut renderer = RecordingRenderer::new();
    let opaque_of = |geometries: Vec<Rectangle<i32, smithay::utils::Physical>>| {
        geometries
            .into_iter()
            .find(|g| g.size == (3, 6).into())
            .expect("the opaque subsurface's element")
    };
    // Where the client's layer draws it (`WindowLayers::observe`'s elements, made at the
    // tree's origin), on the output.
    let seen = WindowLayers::default()
        .observe(&mut renderer, 1, &LayerRoot::Client(window.clone()), scale)
        .expect("what the layer shows");
    let in_layer = opaque_of(seen.elements.iter().map(|e| e.geometry(s)).collect());
    let in_layer = Rectangle::new(in_layer.loc + tree, in_layer.size);
    // Where it is drawn as it is.
    let as_is = opaque_of(
        client_layer_elements(&mut renderer, &window, tree, s, &planned_colors())
            .iter()
            .map(|e| e.geometry(s))
            .collect(),
    );
    assert_eq!(
        (tree.x, in_layer.loc.x, as_is.loc.x),
        (18, 10, 11),
        "the premise: a negative half pixel rounds apart"
    );
    let both = in_layer.intersection(as_is).expect("they overlap");
    assert_eq!(
        w.surely_covered(&out),
        [both],
        "surely covered where the layer places it ({in_layer:?}) and as it is ({as_is:?})"
    );
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: the faces bent by `[effects.cube] deform`, of kokeWM's own cube and of the default
//! package's: when they are bent, what is drawn of them, and what a point hits.

use koke_geom::{Homography, OutputPhysical};
use smithay::backend::renderer::element::{Element as _, Id};

use super::*;
use crate::app::clock::pinned::Pin;
use crate::config::{Config, Deform};
use crate::elements::declared::NodeContent;
use crate::elements::folded::{Lying, SceneFold};

/// kokeWM's own cube, not the package's.
fn built_in() -> Cubed {
    let mut fixture = Fixture::new().expect("a fixture");
    fixture.bypass_trial_markers();
    Cubed::with_row(fixture, true)
}

fn both() -> [(&'static str, Cubed); 2] {
    [("built-in", built_in()), ("declared", Cubed::new())]
}

fn configure(c: &mut Cubed, deform: Deform) {
    let mut config = Config::default();
    config.effects.cube.deform = deform;
    c.fixture.state_mut().use_config(config);
}

/// How the faces that `scene` draws are bent, nearest first.
fn folds(scene: &SceneSnapshot) -> Vec<Option<SceneFold>> {
    let built_in = scene.cube.iter().flat_map(|cube| &cube.faces);
    let declared = scene.declared.iter().flat_map(|mode| &mode.nodes);
    (built_in.map(|face| face.fold.clone()))
        .chain(declared.filter_map(|node| match &node.content {
            NodeContent::Face { fold, .. } => Some(fold.clone()),
            NodeContent::Thumbnails { .. } => None,
        }))
        .collect()
}

/// The way the open cube goes: flat in the frame it opens with, bent as it opens and while it
/// is open, flat again when it has closed. A cube keeps the form it opened with.
#[test]
fn the_faces_are_bent_while_the_cube_is_open() {
    for (which, mut c) in both() {
        configure(&mut c, Deform::Cylinder);
        let start = MonotonicClock.now();
        let at = |ms: u64| (start.checked_add(Duration::from_millis(ms))).expect("a time");
        let pin = Pin::at(start);
        c.press();
        let opening = c.scene(at(0));
        assert!(folds(&opening).iter().all(Option::is_none), "{which}");
        assert_eq!(c.faces(&opening), [vec![c.a]], "{which}");

        // The more a face is bent, the darker its edges are than its middle.
        let mut darkest = |ms: u64| {
            let fold = folds(&c.scene(at(ms)))
                .swap_remove(0)
                .expect("a bent face")
                .fold;
            let shades = fold.shades(1.0);
            let stops = shades.iter().flat_map(|shade| &shade.gradient.stops);
            stops.map(|(_, color)| color[3]).fold(0.0, f32::max)
        };
        let (early, open) = (darkest(60), darkest(400));
        assert!(0.0 < early && early < open, "{which}: {early} {open}");

        configure(&mut c, Deform::None);
        assert!(
            folds(&c.scene(at(400))).iter().all(Option::is_some),
            "{which}"
        );
        pin.set(at(400));
        c.release();
        assert!(
            folds(&c.scene(at(430))).iter().all(Option::is_some),
            "{which}"
        );
        assert!(!shows_a_mode(&c.scene(at(1500))), "{which}");
        drop(pin);

        c.press();
        let next = c.scene(later(400));
        assert!(
            folds(&next).iter().all(Option::is_none),
            "{which}: flat now"
        );
        c.release();
    }
}

/// What lies on a bent face is drawn in the face's pieces and under its shade, nearest face
/// first, over the plain background: nothing of it goes to the frame otherwise.
#[test]
fn a_bent_face_is_drawn_under_its_shade_in_pieces() {
    for (which, mut c) in both() {
        configure(&mut c, Deform::Cylinder);
        c.press();
        c.fixture.pointer_by(-20.0, 0.0);
        let scene = c.scene(later(400));
        assert_eq!(c.faces(&scene), [vec![c.a], vec![c.b]], "{which}");
        let frame = c.fixture.state().output_frame(c.output).expect("a frame");
        let mut recording = RecordingRenderer::new();
        let mut overlay = OverlayCache::new();
        let drawn =
            output_elements(&mut recording, &scene, &frame, &mut overlay).expect("the elements");
        assert!(drawn.unplaced.is_empty(), "{which}: {:?}", drawn.unplaced);
        let kinds: Vec<&str> = (drawn.elements.iter())
            .map(|element| match element {
                OutputElement::Shade(_) => "shade",
                OutputElement::Folded(e) => match e.lying() {
                    Lying::Surface(_) => "window",
                    Lying::Shape(_) => "black",
                    Lying::Picture(_) => "picture",
                },
                OutputElement::Solid(_) => "background",
                OutputElement::Cursor(_) => "pointer",
                _ => "other",
            })
            .collect();
        let face = ["shade", "window", "black"];
        assert_eq!(
            kinds,
            [&["pointer"], &face[..], &face, &["background"]].concat(),
            "{which}"
        );
        let ids: Vec<_> = drawn.elements.iter().map(|e| e.id().clone()).collect();
        let again = c.scene(later(400));
        let again =
            output_elements(&mut recording, &again, &frame, &mut overlay).expect("the elements");
        assert_eq!(drawn.elements.len(), again.elements.len(), "{which}");
        for ((kind, a), b) in kinds.iter().zip(&drawn.elements).zip(&again.elements) {
            assert_eq!(a.id(), b.id(), "{which}: {kind}");
            assert_eq!(a.current_commit(), b.current_commit(), "{which}: {kind}");
        }
        let own = |(i, id): (usize, &Id)| !ids[..i].contains(id);
        assert!(ids.iter().enumerate().all(own), "{which}: an id for each");
    }
}

/// On the package's cube a point hits what is drawn there: the nearest bent face, at the place
/// on it that the eye sees; and no window from a face that turns its back.
#[test]
fn a_point_hits_the_bent_face_drawn_there() {
    for deform in [Deform::Cylinder, Deform::Star] {
        let mut c = Cubed::new();
        configure(&mut c, deform);
        c.press();
        c.fixture.pointer_by(-25.0, 12.0);
        let scene = c.scene(later(400));
        let folds: Vec<_> = folds(&scene)
            .into_iter()
            .map(|f| f.expect("bent").fold)
            .collect();
        let items: Vec<usize> = {
            let state = c.fixture.state();
            let open = state.open_declared(c.output).expect("the cube");
            let frame = open.frame.as_ref().expect("a frame");
            frame
                .hits()
                .map(|node| node.item.expect("a workspace").0)
                .collect()
        };
        assert_eq!(items.len(), folds.len(), "{deform:?}");
        let state = c.fixture.state();
        let open = state.open_declared(c.output).expect("the cube");
        let frame = open.frame.as_ref().expect("a frame");
        let mut hits = 0;
        for (x, y) in (0..80).flat_map(|x| (0..60).map(move |y| (x, y))) {
            let p = Point::new(f64::from(x) * 10.0 + 5.0, f64::from(y) * 10.0 + 5.0);
            let drawn =
                (folds.iter().zip(&items)).find_map(|(fold, item)| Some((*item, fold.at(p)?)));
            let hit = frame
                .hit(p)
                .map(|hit| (hit.item.expect("a workspace").0, hit.at));
            assert_eq!(hit, drawn, "{deform:?} at {p:?}");
            hits += usize::from(hit.is_some());
        }
        assert!(hits > 1500, "{deform:?}: {hits}");
        c.release();
    }
}

/// A window's own turn is taken before the face is bent: its middle is where the flat face's
/// turned point lies on the bent one.
#[test]
fn a_turned_window_lies_on_the_bent_face() {
    for (which, mut c) in both() {
        configure(&mut c, Deform::Cylinder);
        c.fixture.state_mut().fx_mut().set_rotation(c.a, 0.45);
        c.press();
        let scene = c.scene(later(400));
        let fold = folds(&scene).swap_remove(0).expect("bent").fold;
        let state = c.fixture.state();
        let frame = state.output_frame(c.output).expect("a frame");
        let mut recording = RecordingRenderer::new();
        let drawn = output_elements(&mut recording, &scene, &frame, &mut OverlayCache::new())
            .expect("the elements");
        let window = (drawn.elements.iter())
            .find_map(|element| match element {
                OutputElement::Folded(e) => match e.lying() {
                    Lying::Surface(surface) => Some((surface.effect().transform, e.pieces())),
                    _ => None,
                },
                _ => None,
            })
            .expect("the window");
        let (turn, pieces) = window;
        assert_ne!(
            turn,
            Homography::<OutputPhysical, OutputPhysical>::identity(),
            "{which}"
        );
        for piece in pieces {
            let [a, _, _, d] = piece.part;
            let middle = Point::new((a.x() + d.x()) / 2.0, (a.y() + d.y()) / 2.0);
            let turned = turn.map(middle).expect("on the face");
            let seen = piece.map.map(middle).expect("seen");
            let at = fold.at(seen).expect("on the face");
            assert!(
                (at.x() - turned.x()).hypot(at.y() - turned.y()) < 1e-6,
                "{which}: {at:?} for {turned:?}"
            );
        }
        c.release();
    }
}

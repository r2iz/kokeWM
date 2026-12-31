// SPDX-License-Identifier: GPL-3.0-or-later
//! L2: which declared modes are taken for the cube (the default package's, `overview-default`;
//! KO's sample), on worlds of the parity tool's.

use koke_geom::{Point, Rect, Size};
use koke_policy::contract::{Command, DeclareOverview, OverviewOpener};
use koke_time::Clock as _;

use super::DeclaredCube;
use crate::app::clock::MonotonicClock;
use crate::app::overview::cube::prism::{Pose, Prism};
use crate::app::overview::modes::OpenState;
use crate::app::overview::modes::sample::{default_modes, modes};
use crate::app::overview::parity::world::{GroupSpec, Side, World};
use crate::config::CubeConfig;
use crate::testkit::fixture::OutputSpec;

/// The default package's cube.
fn default_cube() -> DeclareOverview {
    default_modes()
        .into_iter()
        .find(|mode| {
            let entry = mode.body.as_ref().and_then(|body| body.entry.as_ref());
            entry.is_some_and(|entry| matches!(entry.kind, OverviewOpener::Pointer(_)))
        })
        .expect("the default package's cube")
}

/// One 1280x800 output with a row of `groups` groups, `mode` declared.
fn declared(groups: u32, mode: DeclareOverview) -> Side {
    let world = World {
        outputs: vec![OutputSpec {
            mode: (1280, 800),
            scale: 120,
        }],
        groups: (1..=groups)
            .map(|id| GroupSpec {
                id,
                cell: Some((id - 1, 0)),
                output: None,
            })
            .collect(),
        windows: Vec::new(),
        shown: vec![(0, 1)],
        config: None,
    };
    let commands = vec![
        Command::ResetDeclarations,
        Command::DeclareOverview(Box::new(mode)),
    ];
    Side::new(&world, commands, MonotonicClock.now())
}

/// The cube that the frames of `mode` at each of `states` are, in order, over a row of
/// `groups`; `None` if the mode may be none.
fn followed(
    groups: u32,
    mode: DeclareOverview,
    states: &[OpenState],
) -> Option<Vec<Option<(Prism, Pose)>>> {
    let id = mode.id;
    let mut side = declared(groups, mode);
    let output = side.fixture.output_id();
    let state = side.fixture.state_mut();
    state.declared_overview_frame(id, output, &OpenState::default())?;
    let held = std::rc::Rc::clone(state.declared_overviews.held(id)?);
    let mut cube = DeclaredCube::of(&held, CubeConfig::default())?;
    let seen = states.iter().map(|open| {
        let frame = state
            .declared_overview_frame(id, output, open)
            .expect("a frame");
        cube.follow(Size::new(1280, 800).unwrap(), open, &frame);
        cube.seen()
    });
    Some(seen.collect())
}

/// An opening, turned, tilted, closer and farther by the wheel.
fn moves() -> Vec<OpenState> {
    let states = [
        (0.0, 0.0, 0.0, 0.0),
        (0.4, 0.0, 0.0, 0.0),
        (1.0, 0.3, 0.2, 0.0),
        (1.0, -2.4, -0.7, 1.3),
        (1.0, 7.0, 0.5, -1.6),
        (0.7, 0.9, -0.785, 9.9),
    ];
    let state = |(open, drag_x, drag_y, wheel)| OpenState {
        open,
        drag_x,
        drag_y,
        wheel,
        ..OpenState::default()
    };
    states.map(state).to_vec()
}

/// The default package's cube is the built-in one's prism, of as many faces as the row has
/// groups, wherever its opening, its drag and its wheel put it: each face the frame draws is
/// where the prism has it.
#[test]
fn the_default_package_s_cube_is_the_built_in_one() {
    let screen = Rect::from_size(Size::new(1280.0, 800.0).unwrap());
    for groups in [2, 3, 4, 6] {
        let states = moves();
        let seen = followed(groups, default_cube(), &states).expect("it may be the cube");
        let mut side = declared(groups, default_cube());
        let output = side.fixture.output_id();
        for (open, seen) in states.iter().zip(seen) {
            let (prism, pose) = seen.unwrap_or_else(|| panic!("{groups} faces at {open:?}"));
            assert_eq!(pose.spin, open.drag_x);
            let frame = side
                .fixture
                .state_mut()
                .declared_overview_frame(default_cube().id, output, open)
                .expect("a frame");
            let faces = prism.faces(&pose, true);
            assert_eq!(
                frame.draws().len(),
                faces.len(),
                "{groups} faces at {open:?}"
            );
            for face in faces {
                let node = (frame.draws().iter())
                    .find(|node| node.item.expect("an item").0 == face.index)
                    .expect("the face's node");
                for (x, y) in [(0.0, 0.0), (1280.0, 0.0), (1280.0, 800.0), (0.0, 800.0)] {
                    let p = Point::new(x, y);
                    let (a, b) = (face.map.map(p).unwrap(), node.map.map(p).unwrap());
                    assert!((a.x() - b.x()).hypot(a.y() - b.y()) < 1e-6, "{a:?} {b:?}");
                }
                assert!((node.tint.brightness - face.brightness).abs() < 1e-9);
                assert_eq!(node.clip, screen);
            }
        }
    }
}

/// A row on tiles of another geometry over the cube's background is not the cube, nor is a
/// mode of another source, nor the cube's own geometry over a background of its own.
#[test]
fn another_geometry_or_background_is_not_the_cube() {
    let mut taken = 0;
    for mode in modes().into_iter().chain(default_modes()) {
        let open = OpenState {
            open: 1.0,
            drag_x: 0.5,
            drag_y: 0.3,
            ..OpenState::default()
        };
        let cube = mode == default_cube();
        let seen = followed(4, mode, &[open]).is_some_and(|seen| seen[0].is_some());
        assert_eq!(seen, cube);
        taken += usize::from(seen);
    }
    assert_eq!(taken, 1);
    let mut plain = default_cube();
    plain.body.as_mut().expect("a body").background_from_config = None;
    assert_eq!(followed(4, plain, &moves()), None);
}

/// A frame that draws no node tells nothing of the mode's geometry: it is no cube before one
/// that does.
#[test]
fn a_frame_without_nodes_is_not_the_cube() {
    let lost = OpenState {
        drag_x: f64::NAN,
        ..OpenState::default()
    };
    let seen = followed(4, default_cube(), &[lost]).expect("it may be the cube");
    assert!(seen[0].is_none(), "{seen:?}");
}

/// The faces of a tube are drawn and hit where no flat face is seen: two of them turned by a
/// quarter both lie along the eye's line, and a row of one group turned away shows its back.
#[test]
fn a_tube_shows_its_faces_where_no_flat_one_is_seen() {
    use std::f64::consts::{FRAC_PI_2, PI};

    let look = CubeConfig {
        deform: crate::config::Deform::Cylinder,
        ..CubeConfig::default()
    };
    let size = Size::new(1280, 800).unwrap();
    for (groups, spin) in [(2, FRAC_PI_2), (2, -FRAC_PI_2), (1, PI * 0.55)] {
        let mode = default_cube();
        let id = mode.id;
        let mut side = declared(groups, mode);
        let output = side.fixture.output_id();
        let state = side.fixture.state_mut();
        state.declared_overview_frame(id, output, &OpenState::default());
        let held = state.declared_overviews.held(id).expect("the mode");
        let mut cube = DeclaredCube::of(&std::rc::Rc::clone(held), look).expect("the cube");
        let mut at = |spin| {
            let open = OpenState {
                open: 1.0,
                drag_x: spin,
                ..OpenState::default()
            };
            let mut frame = state
                .declared_overview_frame(id, output, &open)
                .expect("a frame");
            let flat = frame.draws().len();
            cube.follow(size, &open, &frame);
            let faces = cube.bent().expect("a tube");
            cube.bend(&mut frame);
            (flat, faces, frame)
        };
        assert!(
            !at(0.0).2.draws().is_empty(),
            "{groups} faces from the front"
        );
        let (flat, mut faces, frame) = at(spin);
        assert_eq!(
            flat, 0,
            "{groups} faces turned by {spin}: no flat one is seen"
        );
        faces.retain(|face| face.index < groups as usize);
        assert!(!faces.is_empty(), "{groups} faces turned by {spin}: a tube");
        assert_eq!(frame.draws().len(), faces.len());
        let points = (0..32).flat_map(|i| (0..20).map(move |j| (i, j)));
        let mut hits = 0;
        for (i, j) in points {
            let p = Point::new(f64::from(i) * 40.0 + 20.0, f64::from(j) * 40.0 + 20.0);
            let seen = faces
                .iter()
                .find_map(|face| face.fold.at(p).map(|at| (face.index, at)));
            let hit = frame.hit(p);
            assert_eq!(
                hit.as_ref()
                    .and_then(|hit| hit.item)
                    .map(|(index, _)| index),
                seen.map(|(index, _)| index),
                "{groups} faces turned by {spin}, at {p:?}"
            );
            hits += usize::from(seen.is_some());
        }
        assert!(
            hits > 100,
            "{groups} faces turned by {spin}: {hits} points hit"
        );
    }
}

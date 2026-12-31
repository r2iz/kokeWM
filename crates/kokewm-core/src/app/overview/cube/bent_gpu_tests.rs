// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (feature `gpu-tests`; run through `scripts/check-gpu.sh`): the faces bent by
//! `[effects.cube] deform`, of kokeWM's own cube and of the default package's: against the CPU
//! reference and against each other, what a point of the output shows against what lies there
//! on the face, and their way from the flat faces and back.

use std::rc::Rc;
use std::time::Duration;

use koke_geom::{GlobalLogical, Point, Scale120};
use koke_policy::contract::OverviewOpener;
use koke_render::reference::{Image8, Tolerance, write_ppm};
use koke_time::{Clock as _, MonoTime};

use crate::app::clock::MonotonicClock;
use crate::app::clock::pinned::Pin;
use crate::app::gpu_tests::assert_matches;
use crate::app::overview::parity::cube_gpu_tests::{
    cube_groups, declare_defaults, end_and_let_go, forget_defaults, reference_under, turn_cube,
    white_at,
};
use crate::config::{Config, Deform, Easing};
use crate::elements::declared::NodeContent;
use crate::elements::fold::Fold;
use crate::elements::scene::SceneSnapshot;
use crate::testkit::gpu_fixture::GpuFixture;
use crate::testkit::input_codes::{BTN_LEFT, KEY_LEFTALT, KEY_LEFTCTRL};
use crate::wm::WindowId;

/// Radians that the cube turns for a logical pixel of a drag, as by default.
const SPIN: f64 = 0.02;

fn after(t: MonoTime, by: Duration) -> MonoTime {
    t.checked_add(by).expect("a time")
}

fn configure(gpu: &mut GpuFixture, deform: Deform) {
    let mut config = Config::default();
    config.effects.cube.deform = deform;
    // As far on its way at its start as at its end.
    config.effects.cube.opening.curve = Easing::Linear;
    gpu.fixture().state_mut().use_config(config);
}

/// The bent faces that `scene` draws, nearest first, each with the windows on it.
fn folds(scene: &SceneSnapshot) -> Vec<(Rc<Fold>, Vec<smithay::desktop::Window>)> {
    let built_in = (scene.cube.iter().flat_map(|cube| &cube.faces))
        .filter_map(|face| Some((face.fold.as_ref()?, &face.windows)));
    let declared = (scene.declared.iter().flat_map(|mode| &mode.nodes)).filter_map(|node| {
        match &node.content {
            NodeContent::Face { windows, fold, .. } => Some((fold.as_ref()?, windows)),
            NodeContent::Thumbnails { .. } => None,
        }
    });
    built_in
        .chain(declared)
        .map(|(fold, windows)| {
            let windows = windows.iter().map(|w| w.window.clone()).collect();
            (Rc::clone(&fold.fold), windows)
        })
        .collect()
}

/// What a point of a cube shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Shown {
    Background,
    Black,
    White,
}

/// What `drawn` shows at every point of the output is what lies there on the faces of the
/// scene of `target`: a white window (of `whites`), a face's black, or the background; how many points show a window. Points next to an edge are left out, that
/// between two faces as well (each is smooth there, as the flat cube's are).
fn shows_what_lies_there(
    gpu: &mut GpuFixture,
    what: &str,
    target: MonoTime,
    whites: &[WindowId],
    drawn: &Image8,
) -> usize {
    let output = gpu.fixture().output_id();
    let scene = gpu.fixture().state_mut().scene_at(output, target);
    let folds = folds(&scene);
    assert!(folds.len() > 1, "{what}: {} bent faces", folds.len());
    let state = gpu.fixture().state();
    let k = state
        .output_frame(output)
        .expect("a frame")
        .scale()
        .as_f64();
    let lies = |x: f64, y: f64| {
        let seen = (folds.iter().enumerate())
            .find_map(|(face, (fold, windows))| Some((face, fold.at(Point::new(x, y))?, windows)));
        let Some((face, at, windows)) = seen else {
            return (None, Shown::Background);
        };
        let at = Point::<f64, GlobalLogical>::new(at.x() / k, at.y() / k);
        let white = whites.iter().any(|&id| {
            let window = state.windows().get(id).expect("a window").window();
            let at = match state.window_projection(id) {
                Some(turn) => turn.inverse().and_then(|back| back.map(at).ok()),
                None => Some(at),
            };
            let rect = state.windows().rect(id).expect("placed");
            windows.contains(window) && at.is_some_and(|at| rect.contains_point(at))
        });
        let shown = if white { Shown::White } else { Shown::Black };
        (Some(face), shown)
    };
    let mut white = 0;
    for (x, y) in (2..drawn.width - 2).flat_map(|x| (2..drawn.height - 2).map(move |y| (x, y))) {
        let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
        let expected = lies(px, py);
        const NEAR: [f64; 3] = [-1.5, 0.0, 1.5];
        let mut around = (NEAR.iter()).flat_map(|dx| NEAR.map(|dy| (px + dx, py + dy)));
        if around.any(|(x, y)| lies(x, y) != expected) {
            continue;
        }
        let [red, ..] = drawn.rgba(x, y);
        let shown = match red {
            0 => Shown::Black,
            26 => Shown::Background,
            60.. => Shown::White,
            _ => panic!("{what} at ({x}, {y}): {red}"),
        };
        assert_eq!(shown, expected.1, "{what} at ({x}, {y}): {red}");
        white += usize::from(shown == Shown::White);
    }
    white
}

/// Both cubes with faces of both forms, turned 30° to the right, at the scales 1 and 1.5: a
/// window with a turn of its own over the edge of the face shown, one on the face that comes in.
/// The CPU reference's pixels, one cube's the other's, and every point shows what lies there. A
/// lost device ends the cube; the next one is the same again.
#[test]
fn the_bent_faces_of_both_cubes_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_bent_faces_of_both_cubes_on_the_gpu");
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(&mut gpu, &mut client, (64, 48), false, (20.0, 90.0));
    let b = white_at(&mut gpu, &mut client, (64, 48), false, (150.0, 40.0));
    let d = white_at(&mut gpu, &mut client, (64, 48), false, (240.0, 120.0));
    gpu.fixture().state_mut().fx_mut().set_rotation(a, 0.5);
    let dx = 30f64.to_radians() / SPIN;

    for (deform, wire) in [
        (Deform::Cylinder, 120),
        (Deform::Star, 120),
        (Deform::Star, 180),
    ] {
        let scale = Scale120::from_wire(wire).expect("a scale");
        gpu.set_output(320, 240, scale);
        cube_groups(&mut gpu, &[(a, 1), (b, 1), (d, 4)]);
        configure(&mut gpu, deform);
        let mut built_in = None;
        for which in ["built-in", "after-a-loss", "declared"] {
            let what = format!("bent-{deform:?}-{wire}-{which}").to_lowercase();
            if which == "declared" {
                declare_defaults(&mut gpu, |e| matches!(e.kind, OverviewOpener::Pointer(_)));
            }
            turn_cube(&mut gpu, (160.0, 120.0), dx);
            let target = after(MonotonicClock.now(), Duration::from_millis(400));
            assert!(gpu.present_at(target), "{what}");
            let drawn = gpu.read_output();
            let path = gpu.env().artifact_dir().join(format!("{what}.ppm"));
            write_ppm(&path, &drawn).expect("the picture");
            let expected = reference_under(&mut gpu, target, None);
            assert_matches(&mut gpu, &what, &expected, &drawn, Tolerance::FILTERED);
            let white = shows_what_lies_there(&mut gpu, &what, target, &[a, b, d], &drawn);
            assert!(white > 1000, "{what}: {white}");
            match &built_in {
                None => built_in = Some(drawn),
                Some(first) => {
                    let what = format!("{what}-against-the-first");
                    assert_matches(&mut gpu, &what, first, &drawn, Tolerance::FILTERED);
                }
            }
            if which == "built-in" {
                gpu.fixture().state_mut().effects_device_lost();
                assert!(gpu.fixture().state().overview_shown().is_none(), "{what}");
            }
            end_and_let_go(&mut gpu);
        }
        forget_defaults(&mut gpu);
    }

    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

/// Just after a cube began to open, and just before it has closed, its bent faces are drawn as
/// the flat ones are at that time.
#[test]
fn the_bend_goes_on_from_the_flat_faces_on_the_gpu() {
    let mut gpu = GpuFixture::new("the_bend_goes_on_from_the_flat_faces_on_the_gpu");
    gpu.set_output(320, 240, Scale120::ONE);
    let mut client = gpu.fixture().connect().expect("a client");
    let a = white_at(&mut gpu, &mut client, (64, 48), false, (20.0, 90.0));
    let b = white_at(&mut gpu, &mut client, (64, 48), false, (250.0, 40.0));
    cube_groups(&mut gpu, &[(a, 1), (b, 1)]);
    const A_MOMENT: Duration = Duration::from_micros(20);

    for declared in [false, true] {
        if declared {
            declare_defaults(&mut gpu, |e| matches!(e.kind, OverviewOpener::Pointer(_)));
        }
        let mut flat: Vec<Image8> = Vec::new();
        for deform in [Deform::None, Deform::Cylinder, Deform::Star] {
            configure(&mut gpu, deform);
            let length = gpu.fixture().state().config().effects.cube.opening.duration;
            let opened = after(MonotonicClock.now(), Duration::from_millis(1));
            let pin = Pin::at(opened);
            let fixture = gpu.fixture();
            fixture.pointer_at(160.0, 120.0);
            fixture.key(KEY_LEFTALT, true);
            fixture.key(KEY_LEFTCTRL, true);
            fixture.button(BTN_LEFT, true);
            let mut images = Vec::new();
            let mut draw = |gpu: &mut GpuFixture, target: MonoTime| {
                gpu.present_at(target);
                images.push(gpu.read_output());
            };
            draw(&mut gpu, opened);
            draw(&mut gpu, after(opened, A_MOMENT));
            let let_go = after(opened, length + Duration::from_millis(100));
            gpu.present_at(let_go);
            pin.set(let_go);
            gpu.fixture().button(BTN_LEFT, false);
            gpu.fixture()
                .inject(crate::input::InputEvent::KeyboardReset { held: Vec::new() });
            draw(&mut gpu, after(let_go, length - A_MOMENT));
            assert!(
                gpu.fixture().state().overview_shown().is_some(),
                "{deform:?}"
            );
            pin.set(after(let_go, length + Duration::from_millis(1)));
            draw(&mut gpu, after(let_go, length + Duration::from_millis(1)));
            assert!(
                gpu.fixture().state().overview_shown().is_none(),
                "{deform:?}"
            );
            drop(pin);
            if flat.is_empty() {
                flat = images;
                continue;
            }
            for (at, (flat, bent)) in ["open", "just-open", "just-before-closed", "closed"]
                .into_iter()
                .zip(flat.iter().zip(&images))
            {
                let what = format!("bend-{deform:?}-{declared}-{at}").to_lowercase();
                assert_matches(&mut gpu, &what, flat, bent, Tolerance::FILTERED);
            }
        }
    }

    forget_defaults(&mut gpu);
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

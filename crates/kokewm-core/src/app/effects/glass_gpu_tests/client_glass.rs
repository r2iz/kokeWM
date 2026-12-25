// SPDX-License-Identifier: GPL-3.0-or-later
//! L3 (ADR-040; feature `gpu-tests`): the blur a client asks for behind its surface, through
//! the app's render path on the GPU, over the red and blue background of the decorations'
//! glasses:
//!
//! - a region of rectangles under a transparent client blurs the edge behind the window where
//!   the region says and nowhere else, as the CPU reference does, and to the pixel at a scale
//!   of 1.5 (where the region's edges lie on whole px: how others are rounded is the CPU's
//!   tests'),
//! - the color of a decorated window's frame lies evenly over its client's blur and is not in it,
//! - while a zoom opens a decorated window, its client's blur goes with it, at its alpha, and
//!   under its ghost while it closes.

use super::*;
use crate::app::window_layers::bent::testing::{framed, framed_looking};
use koke_geom::Scale120;
use koke_ui::Style;

/// The rows of the client that its region blurs: the upper of its two rectangles, over the
/// edge; the lower one lies left of the edge.
const REGION: [(i32, i32, i32, i32); 2] = [(10, 10, 100, 30), (10, 50, 30, 20)];

/// The background and a transparent window in front that kokeWM does not decorate, at
/// [`FRONT_AT`], which asks for a blur of [`REGION`].
fn asking(name: &str, scale: Scale120) -> GlassScene {
    let mut gpu = GpuFixture::new(name);
    let mode = |v: i32| (f64::from(v) * scale.as_f64()) as i32;
    gpu.set_output(mode(OUTPUT.0), mode(OUTPUT.1), scale);
    let mut client = gpu.fixture().connect().expect("a client");
    let white = |(width, height)| ShmContents::White { width, height };
    let (red, blue) = ([0x20, 0x20, 0xE0, 0xFF], [0xE0, 0x60, 0x10, 0xFF]);
    let right = (f64::from(RED.0), 0.0);
    map(
        &mut gpu,
        &mut client,
        white(RED),
        Some(red),
        (0.0, 0.0),
        false,
    );
    map(&mut gpu, &mut client, white(BLUE), Some(blue), right, false);
    let front = transparent_front();
    let front = map(&mut gpu, &mut client, front, None, FRONT_AT, false);
    ask(&mut gpu, &mut client, front.0, &REGION);
    GlassScene {
        gpu,
        client,
        front,
        revision: clear((FRONT.0 as u32, FRONT.1 as u32)),
    }
}

fn ask(
    gpu: &mut GpuFixture,
    client: &mut TestClient,
    toplevel: ClientToplevel,
    region: &[(i32, i32, i32, i32)],
) {
    client
        .set_blur_region(toplevel, Some(region))
        .expect("asked");
    client.commit(toplevel).expect("a commit");
    gpu.fixture().roundtrip(client).expect("a roundtrip");
}

/// A decoration that draws nothing: what shows is the client's blur.
fn clear(size: (u32, u32)) -> UiSceneRevision {
    framed_looking(size, Style::default(), None)
}

/// Across the red and blue windows' edge (`edge`, physical px) at `y` (logical px from the
/// client's top) in a frame of `scale`, two px from it on the one side and one on the other.
fn step_at(image: &Image8, scale: f64, y: f64) -> i32 {
    let edge = (f64::from(RED.0) * scale) as u32;
    let y = ((FRONT_AT.1 + y) * scale) as u32;
    i32::from(image.rgba(edge - 2, y)[0]) - i32::from(image.rgba(edge + 1, y)[0])
}

fn assert_blurred_in_its_region_alone(image: &Image8, scale: f64) {
    let inside = step_at(image, scale, 25.0);
    assert!(inside < SHARP / 2, "blurred: {inside}");
    for outside in [4.0, 46.0, 60.0] {
        let step = step_at(image, scale, outside);
        assert!(step >= SHARP - 4, "sharp at {outside}: {step}");
    }
}

#[test]
fn a_clients_region_blurs_through_the_app() {
    let mut s = asking("a_clients_region_blurs_through_the_app", Scale120::ONE);
    let actual = s.frame();
    let expected = s.reference(|_, _| [0; 4]);
    assert_matches(
        &mut s.gpu,
        "client-glass",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    assert_blurred_in_its_region_alone(&actual, 1.0);
    s.finish();
}

/// The reference draws a client's buffer at a scale of 1 only, so this looks at the frame alone:
/// the blur's saturation changes every pixel it covers, and nothing else does.
#[test]
fn a_clients_region_blurs_at_a_fractional_scale_through_the_app() {
    let scale = 1.5;
    let mut s = asking(
        "a_clients_region_blurs_at_a_fractional_scale_through_the_app",
        Scale120::from_wire(180).expect("a scale"),
    );
    let actual = s.frame();
    assert_blurred_in_its_region_alone(&actual, scale);
    let ranges = REGION.map(|(x, y, w, h)| {
        let px = |at: f64, v: i32| ((at + f64::from(v)) * scale) as u32;
        let (left, top) = (px(FRONT_AT.0, x), px(FRONT_AT.1, y));
        (left..px(FRONT_AT.0, x + w), top..px(FRONT_AT.1, y + h))
    });
    let edge = (f64::from(RED.0) * scale) as u32;
    let (red, blue) = (actual.rgba(0, 0), actual.rgba(actual.width - 1, 0));
    for y in 0..actual.height {
        for x in 0..actual.width {
            let behind = if x < edge { red } else { blue };
            let blurred = ranges.iter().any(|(h, v)| h.contains(&x) && v.contains(&y));
            assert_eq!(actual.rgba(x, y) != behind, blurred, "at {x}, {y}");
        }
    }
    s.finish();
}

#[test]
fn a_frames_color_stays_out_of_its_clients_blur_through_the_app() {
    let name = "a_frames_color_stays_out_of_its_clients_blur_through_the_app";
    let green = |size| framed(size, Color(0x00FF_0080), None);
    let mut s = GlassScene::decorated(GpuFixture::new(name), transparent_front(), green);
    ask(&mut s.gpu, &mut s.client, s.front.0, &[(0, 0, 120, 80)]);
    let actual = s.frame();
    let expected = s.reference(|_, _| [0; 4]);
    assert_matches(
        &mut s.gpu,
        "client-glass-frame-color",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    // A column of the client near its left edge, with nothing but red behind it as far as the
    // blur reaches: the client (from 58 to 138) is of one color up to its edges, where the frame
    // ends 3 px past them.
    let middle = actual.rgba(75, 98);
    assert!(middle[1] > 100, "under the green frame: {middle:?}");
    for y in 58..138 {
        let at = actual.rgba(75, y);
        let off = (0..3).map(|c| at[c].abs_diff(middle[c])).max();
        assert!(off <= Some(3), "at {y}: {at:?}, {middle:?} in the middle");
    }
    // Under a frame of half its color what is sharp would be a step of half as much.
    let edge = step(&actual, 98.0);
    assert!(edge < SHARP / 4, "blurred: {edge}");
    s.finish();
}

#[test]
fn a_clients_blur_goes_with_its_window_through_the_app() {
    let name = "a_clients_blur_goes_with_its_window_through_the_app";
    let mut s = GlassScene::decorated(GpuFixture::new(name), transparent_front(), clear);
    ask(&mut s.gpu, &mut s.client, s.front.0, &[(0, 0, 120, 80)]);
    s.frame();
    let start = MonotonicClock.now();
    let zoom = TransitionChoice::Animate(TransitionSpec {
        effect: EffectKind::Zoom,
        duration: Duration::from_millis(400),
        curve: Curve::Linear,
        params: Some(EffectParams::Zoom { from_scale: 0.85 }),
    });
    let window = s.front.1;
    let fx = s.gpu.fixture().state_mut().fx_mut();
    fx.show(window, &zoom, start);
    let target = after(start, 200);
    let actual = s.frame_at(target);
    let mapped = s.mapped_now();
    let expected = s.reference_at(target, None);
    assert_matches(
        &mut s.gpu,
        "client-glass-zoom-t05",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    let (drawn, alpha) = s.drawn_at(target).expect("fx draws the window");
    assert!((alpha - 0.5).abs() < 1e-6, "{drawn:?} at {alpha}");
    let middle = (drawn.top() + drawn.bottom()) / 2.0;
    let under = step(&actual, middle);
    assert!(under < SHARP * 3 / 4, "mixed under {drawn:?}: {under}");
    assert_eq!(mapped, 1, "blurred mapped");
    s.finish();
}

#[test]
fn a_clients_blur_goes_with_its_closing_window_through_the_app() {
    let name = "a_clients_blur_goes_with_its_closing_window_through_the_app";
    let mut s = GlassScene::decorated(seeded_fixture(name), transparent_front(), clear);
    ask(&mut s.gpu, &mut s.client, s.front.0, &[(0, 0, 120, 80)]);
    let mut frames = Frames::default();
    let scene = frames.decorated_scene_at(&mut s.gpu, MonotonicClock.now());
    assert!(s.gpu.present_scene(&scene), "a frame");
    let mut defaults = crate::fx::TransitionDefaults::AT_ONCE;
    defaults.set(
        crate::fx::Trigger::Close,
        Some(TransitionSpec {
            effect: EffectKind::Zoom,
            duration: Duration::from_millis(400),
            curve: Curve::Linear,
            params: Some(EffectParams::Zoom { from_scale: 0.5 }),
        }),
    );
    let state = s.gpu.fixture().state_mut();
    state.set_transition_defaults(defaults);
    let start = MonotonicClock.now();
    s.client.unmap(s.front.0).expect("the window unmaps");
    s.gpu
        .fixture()
        .roundtrip(&mut s.client)
        .expect("a roundtrip");
    let target = after(start, 200);
    let scene = frames.decorated_scene_at(&mut s.gpu, target);
    let [ghost] = &scene.ghosts[..] else {
        panic!("its ghost: {}", scene.ghosts.len());
    };
    let (made, drawn) = (ghost.glass.glasses.len(), ghost.drawn);
    assert!(s.gpu.present_scene(&scene), "a frame");
    let actual = s.gpu.read_output();
    let id = s.gpu.fixture().output_id();
    let reference = s.gpu.fixture().state_mut().scene_at(id, target);
    let expected = s
        .reference_frame_with(reference, |_, _| [0; 4], DrmFourcc::Xrgb8888, |_, _| [0; 4])
        .finish(&EncodeDamage::Full, None);
    assert_matches(
        &mut s.gpu,
        "client-glass-ghost-t05",
        &expected,
        &actual,
        Tolerance::FILTERED,
    );
    let middle = (drawn.top() + drawn.bottom()) / 2.0;
    let under = step(&actual, middle);
    assert!(under < SHARP * 3 / 4, "mixed under {drawn:?}: {under}");
    assert_eq!((made, s.mapped_now()), (1, 1), "its glass, blurred mapped");
    drop(scene);
    let scene = frames.decorated_scene_at(&mut s.gpu, after(start, 450));
    assert!(s.gpu.present_scene(&scene), "a frame");
    drop(scene);
    let state = s.gpu.fixture().state_mut();
    state.set_transition_defaults(crate::fx::TransitionDefaults::AT_ONCE);
    drop(frames);
    s.finish();
}

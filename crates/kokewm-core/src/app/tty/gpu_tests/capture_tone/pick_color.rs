// SPDX-License-Identifier: GPL-3.0-or-later
//! X4's HDR check (m6-plan 3 の 40, 2.1 の 13, appendix C's C-27; the nested and headless
//! modes have no HDR output): `PickColor` on the TTY's HDR10 output on the real GPU, its scene
//! the debug HDR pattern over a full-screen SDR white window, answers each pixel as the
//! output's own capture (grim's shm path) holds it, code for code: its SDR copy, M3's clip
//! without an HDR window and the tone map with one; each value is that encode of the pixel's
//! blend-space color (within the GPU's one code).

use koke_dbus::Reply;
use koke_dbus::mutter::{PickId, PickKind, PickRequest, Picked};
use koke_geom::Point;
use koke_gpu::testing::GpuSlot;

use super::{
    Captured, Sample, Session, TOLERANCE, capture_frame, codes, hdr_session, near, pattern_samples,
    pq_steps, show_hdr_window, white_points,
};
use crate::input::InputEvent;
use crate::output::capture::CaptureTone;
use crate::testkit::input_codes::BTN_LEFT;

/// The pattern's points the picks are made at: the PQ steps, the first colored solids, and
/// the white window's points; each with its blend-space color.
fn points(s: &mut Session) -> Vec<((usize, usize), [f64; 3])> {
    let samples = pattern_samples(s);
    let steps = pq_steps(&samples);
    let colored = samples
        .iter()
        .filter(|s| !(s.color[0] == s.color[1] && s.color[1] == s.color[2]))
        .take(8);
    let mut points: Vec<_> = steps
        .into_iter()
        .chain(colored)
        .map(|Sample { at, color }| (*at, *color))
        .collect();
    points.extend(white_points(s).into_iter().map(|at| (at, [1.0; 3])));
    points
}

/// Picks the color of pixel (`x`, `y`) of the output as the user does (pick number `n`): the
/// pointer on the pixel's center, a left click; its codes.
fn pick(s: &mut Session, n: u64, (x, y): (usize, usize)) -> [u8; 3] {
    let (answer, reply) = Reply::channel();
    s.app.runtime.state_mut().begin_pick(
        PickRequest {
            id: PickId::from_raw(n),
            kind: PickKind::Color,
        },
        answer,
    );
    s.until_app("the pick is open", |s| {
        s.app.runtime.state().screenshot_owns_input()
    });
    let output = s.head().id;
    s.app.on_input(InputEvent::PointerMotionAbsolute {
        output,
        at: Point::new(x as f64 + 0.5, y as f64 + 0.5),
        time_us: 10_000 * n,
    });
    for pressed in [true, false] {
        s.app.on_input(InputEvent::PointerButton {
            button: BTN_LEFT,
            pressed,
            time_us: 10_000 * n + 1,
        });
    }
    s.until_app("the color is picked", |s| {
        !s.app.runtime.state().screenshot_owns_input()
    });
    let picked = reply
        .wait_blocking(std::time::Duration::ZERO)
        .expect("an answer");
    let Ok(Picked::Color(color)) = picked else {
        panic!("a color at ({x}, {y}): {picked:?}");
    };
    color.map(|c| {
        let code = (c * 255.0).round();
        assert_eq!(code, c * 255.0, "a code over 255: {c}");
        code as u8
    })
}

/// Picks each of `points` and compares it with `captured` (the output's capture) and with
/// `tone`'s encode of the point's color.
fn assert_picks_are_the_capture(
    s: &mut Session,
    first: u64,
    points: &[((usize, usize), [f64; 3])],
    captured: &Captured,
    tone: CaptureTone,
    what: &str,
) {
    let plan = tone.encode_plan(true);
    for (n, &((x, y), color)) in points.iter().enumerate() {
        let picked = pick(s, first + n as u64, (x, y));
        assert_eq!(
            picked,
            captured.at(x, y),
            "{what}: the pick at ({x}, {y}) is not the capture's"
        );
        let expected = codes(&plan, color);
        assert!(
            near(picked, expected),
            "{what}: ({x}, {y}) of {color:?} picks {picked:?}, not {expected:?} ± {TOLERANCE}"
        );
    }
}

/// `pick_color_on_an_hdr_output_is_its_captures_sdr_copy`: without an HDR window, each pick
/// on the HDR output is the clipped capture's code; with one shown, the tone-mapped
/// capture's (SDR white 243).
#[test]
fn pick_color_on_an_hdr_output_is_its_captures_sdr_copy() {
    let _slot = GpuSlot::acquire();
    let (mut s, _client, mut grim, session) = hdr_session();
    let points = points(&mut s);
    let clipped = capture_frame(&mut s, &mut grim, session);
    assert_picks_are_the_capture(&mut s, 1, &points, &clipped, CaptureTone::Clip, "the clip");

    let mut hdr_app = s.connect();
    show_hdr_window(&mut s, &mut hdr_app);
    let points: Vec<_> = {
        let white = white_points(&mut s);
        points
            .into_iter()
            .filter(|(at, color)| *color != [1.0; 3] || white.contains(at))
            .collect()
    };
    let tone_mapped = capture_frame(&mut s, &mut grim, session);
    let (x, y) = white_points(&mut s)[0];
    assert!(
        near(tone_mapped.at(x, y), [243; 3]),
        "the capture is tone mapped"
    );
    assert_picks_are_the_capture(
        &mut s,
        100,
        &points,
        &tone_mapped,
        CaptureTone::ToneMapped,
        "the tone map",
    );
    grim.destroy_capture(session);
    s.end();
}

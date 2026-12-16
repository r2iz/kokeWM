// SPDX-License-Identifier: GPL-3.0-or-later
//! W3's L3 (m5b-plan 4.11; ADR-029 decision 25), and its end-to-end check of the TTY mode
//! (`capture_hdr_clip_unchanged`, `capture_hdr_tonemapped`: the nested and headless modes
//! have no HDR output): an image-copy capture (grim's shm path) of an HDR10 output on the
//! real GPU, its scene `--debug-hdr-pattern` over a full-screen SDR white window.
//!
//! - Without an HDR window the capture is M3's clip: every opaque solid of the pattern is
//!   SDR's encode of its color (within the GPU's one code), the white window 255, every PQ
//!   step from SDR white up 255.
//! - With an HDR window (a small PQ-tagged one) shown, it is the tone-mapped capture: the
//!   white window 243 ± 1, every opaque solid the tone-mapped encode of its color ± 1, the
//!   neutral content below the knee as clipped ± 1, the PQ steps monotonic, those just above
//!   SDR white compressed below 255.
//! - Once the HDR window is gone, the capture is clipped again after the hold, though the
//!   scene does not change: the loop wakes at the hold's end and draws the frame the capture
//!   waits for.
//!
//! And `PickColor` on the same HDR output (m6-plan X4): [`pick_color`].

mod pick_color;

use std::time::Duration;

use koke_color::{BlendSpace, EncodePlan, OutputColor};
use koke_gpu::testing::GpuSlot;
use koke_time::Clock as _;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries, TransferFunction,
};

use super::{LIMITS, Session, hdr, since};
use crate::app::capture::TONE_HOLD;
use crate::app::clock::MonotonicClock;
use crate::backend::tty::color::ConnectorColor as _;
use crate::elements::scene::{SceneOverlay, SceneSnapshot};
use crate::output::capture::CaptureTone;
use crate::testkit::client::{
    CaptureFrameState, ClientCapture, ClientToplevel, ParamsRequest, ShmContents, TestClient,
};

/// The output's mode, at scale 1: logical pixels are physical ones.
const MODE: (i32, i32) = (1280, 720);
/// The GPU's encode is within one code of koke-color's.
const TOLERANCE: u8 = 1;
/// The size of the HDR window.
const HDR_WINDOW: (i32, i32) = (64, 48);
/// The knee of the tone curve, in linear light relative to SDR white (m5b-tables 4.6).
const KNEE: f64 = 0.8;
const PERCEPTUAL: u32 = 0;

/// A captured frame: 8-bit RGB of each pixel, rows top-down.
struct Captured {
    width: usize,
    bytes: Vec<u8>,
}

impl Captured {
    /// The red, green and blue codes at (`x`, `y`) (ARGB8888: B, G, R, A in memory).
    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let i = (y * self.width + x) * 4;
        [self.bytes[i + 2], self.bytes[i + 1], self.bytes[i]]
    }
}

/// One opaque solid of the pattern that nothing in front of it covers at its center: where
/// it is sampled and its blend-space color.
struct Sample {
    at: (usize, usize),
    color: [f64; 3],
}

/// The pattern's opaque solids, each sampled at its center where no solid in front of it
/// reaches (the translucent whites of the strip and the highlights under them are left out).
fn pattern_samples(s: &mut Session) -> Vec<Sample> {
    let id = s.head().id;
    let frame = s
        .app
        .runtime
        .state()
        .output_frame(id)
        .expect("the output's frame");
    let mut snapshot = SceneSnapshot::default();
    s.app.debug.add_to(&mut snapshot, &frame, Duration::ZERO);
    let solids: Vec<_> = snapshot
        .overlays
        .iter()
        .filter_map(|o| match o {
            SceneOverlay::Solid(solid) => Some(solid),
            _ => None,
        })
        .collect();
    let mut samples = Vec::new();
    for (i, solid) in solids.iter().enumerate() {
        let [r, g, b, a] = solid.color.components();
        if a < 1.0 {
            continue;
        }
        let r_ = solid.rect;
        let (cx, cy) = (
            (r_.left() + r_.right()) / 2.0,
            (r_.top() + r_.bottom()) / 2.0,
        );
        let covered = solids[..i].iter().any(|front| {
            let f = front.rect;
            (f.left() - 1.0..f.right() + 1.0).contains(&cx)
                && (f.top() - 1.0..f.bottom() + 1.0).contains(&cy)
        });
        if covered || r_.width() < 4.0 || r_.height() < 4.0 {
            continue;
        }
        samples.push(Sample {
            at: (cx as usize, cy as usize),
            color: [f64::from(r), f64::from(g), f64::from(b)],
        });
    }
    assert!(
        samples.len() > 30,
        "the pattern's solids: {}",
        samples.len()
    );
    samples
}

/// The PQ steps' samples, left to right: the neutral solids brighter than black of the
/// pattern's first row.
fn pq_steps(samples: &[Sample]) -> Vec<&Sample> {
    let top = samples.iter().map(|s| s.at.1).min().expect("samples");
    let mut steps: Vec<_> = samples
        .iter()
        .filter(|s| s.at.1 == top && s.color[0] == s.color[1] && s.color[1] == s.color[2])
        .collect();
    steps.sort_by_key(|s| s.at.0);
    assert_eq!(steps.len(), 16, "the 16 PQ steps");
    steps
}

/// `plan`'s 8-bit codes of blend-space `rgb`.
fn codes(plan: &EncodePlan, rgb: [f64; 3]) -> [u8; 3] {
    plan.apply(rgb).map(|v| (v * 255.0).round() as u8)
}

fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= TOLERANCE)
}

/// Every sample of `captured` is `plan`'s encode of its color.
fn assert_encoded(captured: &Captured, samples: &[Sample], plan: &EncodePlan, what: &str) {
    for sample in samples {
        let (x, y) = sample.at;
        let shown = captured.at(x, y);
        let expected = codes(plan, sample.color);
        assert!(
            near(shown, expected),
            "{what}: ({x}, {y}) of {:?} shows {shown:?}, not {expected:?}",
            sample.color
        );
    }
}

/// Maps a full-screen window of `client` that shows opaque SDR white, and waits until a
/// frame with it is on the screen.
fn show_white_window(s: &mut Session, client: &mut TestClient) {
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let queued = s.queued();
    let (width, height) = MODE;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    s.until(
        client,
        "a frame with the window is on the screen",
        |s, _| s.queued() > queued && !s.flip_pending(),
    );
}

/// Maps a small window of `client` described as PQ on BT.2020 (an HDR window), and waits
/// until a frame with it is on the screen.
fn show_hdr_window(s: &mut Session, client: &mut TestClient) -> ClientToplevel {
    let manager = client.bind_color_manager(2).expect("a color manager");
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    let surface = client
        .get_color_surface(manager, toplevel)
        .expect("a color surface");
    let creator = client.create_params(manager).expect("a creator");
    for request in [
        ParamsRequest::TfNamed(TransferFunction::St2084Pq.into()),
        ParamsRequest::PrimariesNamed(Primaries::Bt2020.into()),
    ] {
        client.params(creator, request).expect("a request");
    }
    let description = client.create_from_params(creator).expect("a description");
    s.settle(client);
    client
        .set_surface_description(surface, description, PERCEPTUAL)
        .expect("a set");
    let queued = s.queued();
    let (width, height) = HDR_WINDOW;
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::White { width, height })
        .expect("the buffer commit");
    s.until(
        client,
        "a frame with the HDR window is on the screen",
        |s, _| s.queued() > queued && !s.flip_pending(),
    );
    toplevel
}

/// A capture session of the output, told its buffers.
fn start_capture(s: &mut Session, grim: &mut TestClient) -> ClientCapture {
    let output = s.head().name.clone();
    let session = grim.capture_output(&output, false).expect("a session");
    s.until(grim, "the session is told its buffers", |_, c| {
        c.capture_constraints(session).is_some_and(|k| k.dones > 0)
    });
    session
}

/// A frame of `session` asked for, and its pixels once it is ready.
fn capture_frame(s: &mut Session, grim: &mut TestClient, session: ClientCapture) -> Captured {
    let (width, height) = MODE;
    let frame = grim.capture_frame(session, width, height).expect("a frame");
    s.until(grim, "the frame is ready", |_, c| {
        c.capture_frame_state(frame) == Some(CaptureFrameState::Ready)
    });
    let bytes = grim.capture_frame_pixels(frame).expect("its pixels");
    grim.destroy_capture_frame(frame);
    Captured {
        width: usize::try_from(width).expect("a width"),
        bytes,
    }
}

/// Points of the white window (the left third, which the pattern leaves free) away from the
/// HDR window, if `s` shows one.
fn white_points(s: &mut Session) -> Vec<(usize, usize)> {
    let snapshot = s.app.runtime.state().scene_snapshot();
    let hdr: Vec<_> = snapshot
        .windows
        .iter()
        .filter(|w| {
            let size = w.window.geometry().size;
            (size.w, size.h) == HDR_WINDOW
        })
        .map(|w| (w.loc.x(), w.loc.y()))
        .collect();
    let (w, h) = (f64::from(MODE.0), f64::from(MODE.1));
    let candidates = [
        (0.05, 0.05),
        (0.05, 0.95),
        (0.3, 0.5),
        (0.15, 0.75),
        (0.25, 0.2),
    ];
    let points: Vec<_> = candidates
        .iter()
        .map(|(fx, fy)| (fx * w, fy * h))
        .filter(|&(x, y)| {
            hdr.iter().all(|&(hx, hy)| {
                let (hw, hh) = (f64::from(HDR_WINDOW.0), f64::from(HDR_WINDOW.1));
                !(hx - 8.0..hx + hw + 8.0).contains(&x) || !(hy - 8.0..hy + hh + 8.0).contains(&y)
            })
        })
        .map(|(x, y)| (x as usize, y as usize))
        .collect();
    assert!(points.len() >= 3, "{points:?}");
    points
}

fn assert_white(captured: &Captured, points: &[(usize, usize)], white: u8, what: &str) {
    for &(x, y) in points {
        let shown = captured.at(x, y);
        assert!(
            near(shown, [white; 3]),
            "{what}: the white window at ({x}, {y}) shows {shown:?}, not {white}"
        );
    }
}

/// An HDR10 session with the pattern over a full-screen SDR white window, a client of it
/// and a capture session of the output.
fn hdr_session() -> (Session, TestClient, TestClient, ClientCapture) {
    let mut s = Session::start_on(&["--tty-hdr", "on", "--debug-hdr-pattern"], LIMITS, MODE);
    s.first_frame();
    assert_eq!(*s.app.kms.written(), hdr());
    let mut client = s.connect();
    show_white_window(&mut s, &mut client);
    let mut grim = s.connect();
    let session = start_capture(&mut s, &mut grim);
    (s, client, grim, session)
}

/// The counts of the session: (`hdr_clipped`, `hdr_tonemapped`).
fn counts(s: &mut Session) -> (u64, u64) {
    let sessions = s.app.runtime.state_mut().capture_sessions();
    assert_eq!(sessions.len(), 1, "one session");
    (sessions[0].hdr_clipped, sessions[0].hdr_tonemapped)
}

/// `capture_hdr_clip_unchanged`: without an HDR window an HDR output's capture is M3's
/// clip, and counts nothing (the pattern is kokeWM's own, no window's).
#[test]
fn capture_hdr_clip_unchanged() {
    let _slot = GpuSlot::acquire();
    let (mut s, _client, mut grim, session) = hdr_session();
    let samples = pattern_samples(&mut s);
    let white = white_points(&mut s);

    let captured = capture_frame(&mut s, &mut grim, session);

    let sdr = OutputColor::Sdr.encode_plan();
    assert_eq!(CaptureTone::Clip.encode_plan(true), sdr, "M3's encode");
    assert_encoded(&captured, &samples, &sdr, "the clip");
    assert_white(&captured, &white, 255, "the clip");
    for step in pq_steps(&samples) {
        if step.color[0] >= 1.0 {
            let (x, y) = step.at;
            assert_eq!(
                captured.at(x, y),
                [255; 3],
                "a step from SDR white up is 255"
            );
        }
    }
    assert_eq!(counts(&mut s), (0, 0));
    grim.destroy_capture(session);
    s.end();
}

/// `capture_hdr_tonemapped`: with an HDR window shown, the capture is tone mapped: SDR
/// white 243 ± 1, each solid its tone-mapped encode ± 1, the neutral content below the knee
/// as the clip shows it ± 1, the highlights monotonic and compressed; counted
/// `hdr_tonemapped`. Once the window is gone, a frame the capture waits for comes after the
/// hold, clipped again, though nothing in the scene changed.
#[test]
fn capture_hdr_tonemapped() {
    let _slot = GpuSlot::acquire();
    let (mut s, _client, mut grim, session) = hdr_session();
    let samples = pattern_samples(&mut s);
    let mut hdr_app = s.connect();
    let hdr_window = show_hdr_window(&mut s, &mut hdr_app);
    let white = white_points(&mut s);

    // No capture saw the HDR window before this one.
    let before = MonotonicClock.now();
    let captured = capture_frame(&mut s, &mut grim, session);

    let tone_mapped = CaptureTone::ToneMapped.encode_plan(true);
    let sdr = OutputColor::Sdr.encode_plan();
    assert_white(&captured, &white, 243, "the tone map");
    assert_encoded(&captured, &samples, &tone_mapped, "the tone map");
    let below_knee = samples.iter().filter(|s| {
        s.color
            .iter()
            .all(|&v| BlendSpace::TRANSFER.decode(v) < KNEE)
    });
    for sample in below_knee {
        let (x, y) = sample.at;
        let clipped = codes(&sdr, sample.color);
        assert!(
            near(captured.at(x, y), clipped),
            "below the knee: ({x}, {y}) shows {:?}, the clip {clipped:?}",
            captured.at(x, y)
        );
    }
    let steps: Vec<u8> = pq_steps(&samples)
        .iter()
        .map(|s| captured.at(s.at.0, s.at.1)[0])
        .collect();
    assert!(
        steps.windows(2).all(|w| w[0] <= w[1]),
        "monotonic: {steps:?}"
    );
    // 300, 500 and 700 cd/m² (steps 7 to 9): above SDR white, compressed below 255.
    assert!(
        steps[7..10].iter().all(|&c| c > 243 && c < 255),
        "compressed: {steps:?}"
    );
    assert_eq!(counts(&mut s), (0, 1));

    hdr_app.unmap(hdr_window).expect("an unmap");
    s.settle(&mut hdr_app);
    let held = capture_frame(&mut s, &mut grim, session);
    assert!(since(before) < TONE_HOLD, "the hold is not over yet");
    assert_white(&held, &white, 243, "held");

    // The frames that follow are tone mapped until the hold ends; the first clipped one
    // comes then (drawn at the hold's end if the scene stopped changing).
    let mut tone_mapped_frames = 2;
    let clipped = loop {
        let next = capture_frame(&mut s, &mut grim, session);
        let (x, y) = white[0];
        if next.at(x, y) == [255; 3] {
            break next;
        }
        assert_white(&next, &white, 243, "within the hold");
        tone_mapped_frames += 1;
        assert!(tone_mapped_frames < 1000, "the hold ends");
    };
    assert!(
        since(before) >= TONE_HOLD,
        "clipped again after the hold: {:?}",
        since(before)
    );
    assert_white(&clipped, &white, 255, "after the hold");
    assert_encoded(&clipped, &samples, &sdr, "after the hold");
    assert_eq!(counts(&mut s), (0, tone_mapped_frames));
    grim.destroy_capture(session);
    s.end();
}

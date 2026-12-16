// SPDX-License-Identifier: GPL-3.0-or-later
//! The capture's tone mapping on a real start (m5b-plan 6.1's full tier, 4.11, W3): an
//! image-copy capture of a window (ext-foreign-toplevel's source, an shm buffer as grim's)
//! encodes the window's own layer, its decoded values before any output's adaptation, so an
//! HDR window (one its adaptation curves: J-2931) is captured tone mapped toward SDR white on
//! the nested output too (J-2939), and the frames are counted (`debug capture`'s
//! `hdr_tonemapped_frames`). Without an HDR window the capture is M3's clip, byte for byte;
//! once the HDR content is gone it is clipped again after the hold (a second). A capture of
//! the SDR output itself never tone maps (J-2937): it shows the screen. The HDR output's own
//! capture paths are the TTY's on the fake KMS device (`app::tty::gpu_tests::capture_tone`;
//! J-2945).

use std::time::Duration;

use koke_color::{BufferFormat, EncodePlan, NamedPrimaries, OutputColor, SurfaceColorState, Tf};
use koke_ipc::{Request, Response, reply};
use kokewm_core::testkit::client::{
    CaptureFrameState, ClientCapture, ClientColorManager, ClientImageDescription, ClientToplevel,
    ParamsRequest, ShmContents, TestClient,
};
use wayland_client::protocol::wl_shm;

use crate::artifacts::Artifacts;
use crate::color_reference::{
    self as reference, WindowColor, opaque_pattern_texel, tone_mapped_capture,
};
use crate::deadline::{Deadline, poll};
use crate::headless::ask;
use crate::image::RgbImage;
use crate::nested_session::{Host, NestedSession};
use crate::pattern_window::BUFFER;
use crate::sway::HostRenderer;

const TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(10);
/// The capture's hold before it clips again (`app::capture::TONE_HOLD`), and the part of it
/// a capture loop that runs every frame must see at least.
const HOLD: Duration = Duration::from_secs(1);
const HOLD_SEEN: Duration = Duration::from_millis(800);
/// The XML's numbers: st2084_pq, bt2020, perceptual.
const PQ: u32 = 11;
const BT2020: u32 = 6;
const PERCEPTUAL: u32 = 0;

/// Round trips with `client` until `done` holds.
fn until(client: &mut TestClient, what: &str, done: impl Fn(&TestClient) -> bool) {
    let reached = poll(TIMEOUT, POLL, || {
        client
            .roundtrip_blocking()
            .unwrap_or_else(|e| panic!("{what}: the connection to kokewm failed: {e:?}"));
        done(client).then_some(())
    });
    assert!(reached.is_some(), "{what}: not within {TIMEOUT:?}");
}

/// The window of the opaque 8-bit pattern, its color manager and its color object.
struct PatternWindow {
    client: TestClient,
    toplevel: ClientToplevel,
    manager: ClientColorManager,
    pq: ClientImageDescription,
}

impl PatternWindow {
    /// Maps the window untagged, with a ready PQ description at hand.
    fn open(s: &NestedSession) -> Self {
        let mut client = s.kokewm.connect();
        let manager = client.bind_color_manager(2).expect("a manager");
        let toplevel = client.create_toplevel().expect("a toplevel");
        until(&mut client, "the configure", |c| c.is_configured(toplevel));
        client
            .ack_configure_and_attach_shm(
                toplevel,
                ShmContents::PatternIn(wl_shm::Format::Xrgb8888),
            )
            .expect("the pattern");
        let creator = client.create_params(manager).expect("a creator");
        for request in [
            ParamsRequest::TfNamed(PQ),
            ParamsRequest::PrimariesNamed(BT2020),
        ] {
            client.params(creator, request).expect("a request");
        }
        let pq = client.create_from_params(creator).expect("a description");
        until(&mut client, "the description", |c| {
            !c.image_description_events(pq).is_empty()
        });
        Self {
            client,
            toplevel,
            manager,
            pq,
        }
    }

    /// Tags the window st2084_pq on BT.2020 by a commit of the description alone; returns
    /// its color object.
    fn tag_pq(&mut self) -> kokewm_core::testkit::client::ClientColorSurface {
        let color = self
            .client
            .get_color_surface(self.manager, self.toplevel)
            .expect("a color object");
        self.client
            .set_surface_description(color, self.pq, PERCEPTUAL)
            .expect("a set");
        self.client.commit(self.toplevel).expect("the description");
        self.client.roundtrip_blocking().expect("a round trip");
        color
    }
}

/// A capture client and its session.
struct Capturer {
    client: TestClient,
    capture: ClientCapture,
    size: (u32, u32),
}

impl Capturer {
    /// A session of the only window's capture.
    fn of_the_window(s: &NestedSession) -> Self {
        let mut client = s.kokewm.connect();
        client.bind_toplevel_list().expect("the toplevel list");
        until(&mut client, "the toplevel list", |c| {
            !c.foreign_toplevels().is_empty()
        });
        let capture = client.capture_foreign_toplevel(0).expect("a session");
        Self::constrained(client, capture)
    }

    /// A session of the capture of the output named `output`.
    fn of_the_output(s: &NestedSession, output: &str) -> Self {
        let mut client = s.kokewm.connect();
        client.roundtrip_blocking().expect("the outputs");
        let capture = client.capture_output(output, false).expect("a session");
        Self::constrained(client, capture)
    }

    fn constrained(mut client: TestClient, capture: ClientCapture) -> Self {
        until(&mut client, "the session's constraints", |c| {
            c.capture_constraints(capture).is_some_and(|c| c.dones > 0)
        });
        let (w, h) = client
            .capture_constraints(capture)
            .and_then(|c| c.size)
            .expect("a buffer size");
        Self {
            client,
            capture,
            size: (w, h),
        }
    }

    /// Captures a frame into a new shm buffer (ARGB8888), as grim does: its picture.
    fn frame(&mut self) -> RgbImage {
        let (w, h) = self.size;
        let frame = self
            .client
            .capture_frame(self.capture, w as i32, h as i32)
            .expect("a frame");
        until(&mut self.client, "the capture frame", |c| {
            matches!(
                c.capture_frame_state(frame),
                Some(CaptureFrameState::Ready | CaptureFrameState::Failed(_))
            )
        });
        assert_eq!(
            self.client.capture_frame_state(frame),
            Some(CaptureFrameState::Ready),
            "the capture frame"
        );
        let pixels = self
            .client
            .capture_frame_pixels(frame)
            .expect("the frame's buffer");
        self.client.destroy_capture_frame(frame);
        RgbImage::from_fn(w, h, |x, y| {
            let at = ((y * w + x) * 4) as usize;
            [pixels[at + 2], pixels[at + 1], pixels[at]]
        })
    }
}

/// The capture sessions `debug capture` lists.
fn sessions(s: &NestedSession) -> Vec<reply::CaptureSession> {
    let response = ask(&s.sway, &s.kokewm, &Request::DebugCapture);
    let Response::Ok(payload) = response else {
        panic!("debug capture was refused: {response:?}");
    };
    reply::decode::<reply::Captures>(payload)
        .expect("the capture sessions")
        .sessions
}

/// The frames of the toplevel capture session that were tone mapped.
fn tonemapped_frames(s: &NestedSession, source: &str) -> u64 {
    sessions(s)
        .iter()
        .find(|session| session.source == source)
        .map(|session| session.hdr_tonemapped_frames)
        .unwrap_or_else(|| panic!("no {source} session: {:?}", sessions(s)))
}

/// The pattern as a capture of the window's layer holds it in `window`'s color, encoded by
/// `encode`.
fn captured_pattern(window: &WindowColor, encode: &EncodePlan) -> RgbImage {
    let (w, h) = BUFFER;
    RgbImage::from_fn(w, h, |x, y| {
        window.captured(opaque_pattern_texel(x, y), encode)
    })
}

fn untagged() -> WindowColor {
    WindowColor::of(&SurfaceColorState::untagged(BufferFormat::Unorm8Rgb))
}

fn pq() -> WindowColor {
    WindowColor::of(&SurfaceColorState {
        description: Some(reference::described(Tf::St2084Pq, NamedPrimaries::Bt2020)),
        ..SurfaceColorState::untagged(BufferFormat::Unorm8Rgb)
    })
}

/// Captures `capturer` until a frame is within `tolerance` of `expected` (the `step`):
/// that frame, or a panic with the last one's difference.
fn capture_until(
    capturer: &mut Capturer,
    artifacts: &Artifacts,
    step: &str,
    expected: &RgbImage,
    tolerance: u8,
) -> RgbImage {
    let mut last = None;
    let found = poll(TIMEOUT, POLL, || {
        let frame = capturer.frame();
        let close = frame.diff_at(expected, (0, 0)).max <= tolerance;
        last = Some(frame.clone());
        close.then_some(frame)
    });
    found.unwrap_or_else(|| {
        let last = last.expect("a frame");
        let file = step.replace(' ', "-");
        artifacts.write(&format!("{file}.ppm"), last.to_ppm());
        artifacts.write(&format!("{file}-expected.ppm"), expected.to_ppm());
        panic!(
            "{step}: no capture within {tolerance} codes: {}",
            last.diff_at(expected, (0, 0))
        )
    })
}

/// m5b-plan 6.1's `nested_capture_hdr_tonemapped`: a capture of a PQ window holds its decoded
/// pattern tone mapped toward SDR white within a code (the window's layer, whatever the SDR
/// output shows), and `debug capture` counts its frames as tone mapped.
#[test]
fn nested_capture_hdr_tonemapped() {
    let mut s = NestedSession::start(
        Artifacts::new("nested_capture_hdr_tonemapped"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let mut window = PatternWindow::open(&s);
    let mut capturer = Capturer::of_the_window(&s);
    assert_eq!(capturer.size, BUFFER);
    window.tag_pq();
    let pq = pq();
    assert!(pq.is_hdr());
    capture_until(
        &mut capturer,
        &s.artifacts,
        "pq tone mapped",
        &captured_pattern(&pq, &tone_mapped_capture()),
        1,
    );
    assert!(tonemapped_frames(&s, "toplevel") >= 1, "{:?}", sessions(&s));

    drop(capturer);
    drop(window);
    s.close_from_host();
}

/// m5b-plan 6.1's `nested_capture_hdr_clip_unchanged`: without an HDR window a capture of the
/// window is M3's, byte for byte, and counts no tone-mapped frame; while the window is PQ, a
/// capture of the SDR output shows the screen's SDR picture (no tone mapping, none counted);
/// once the window is untagged again, the window's captures stay tone mapped for the hold
/// and are then M3's again, byte for byte.
#[test]
fn nested_capture_hdr_clip_unchanged() {
    let mut s = NestedSession::start(
        Artifacts::new("nested_capture_hdr_clip_unchanged"),
        Host::full_hd(HostRenderer::Vulkan, 1.0),
        &[],
    );
    let mut window = PatternWindow::open(&s);
    let mut capturer = Capturer::of_the_window(&s);
    let sdr = OutputColor::Sdr.encode_plan();
    let clipped = captured_pattern(&untagged(), &sdr);
    capture_until(&mut capturer, &s.artifacts, "untagged", &clipped, 0);
    assert_eq!(tonemapped_frames(&s, "toplevel"), 0);

    let color = window.tag_pq();
    let pq = pq();
    capture_until(
        &mut capturer,
        &s.artifacts,
        "pq tone mapped",
        &captured_pattern(&pq, &tone_mapped_capture()),
        1,
    );
    let status = ask(&s.sway, &s.kokewm, &Request::OutputStatus);
    let Response::Ok(payload) = status else {
        panic!("the status was refused: {status:?}");
    };
    let status = reply::decode::<reply::OutputStatuses>(payload).expect("the status");
    let name = status.outputs[0].name.clone();
    let mut output = Capturer::of_the_output(&s, &name);
    let screen = output.frame();
    let shown = RgbImage::from_fn(BUFFER.0, BUFFER.1, |x, y| {
        pq.shown(opaque_pattern_texel(x, y))
    });
    let diff = screen.diff_at(&shown, (0, 0));
    assert!(
        diff.max <= 1,
        "the output's capture shows the screen: {diff}"
    );
    assert_eq!(tonemapped_frames(&s, "output"), 0, "{:?}", sessions(&s));
    drop(output);

    window
        .client
        .destroy_color_surface(color)
        .expect("destroyed");
    window.client.commit(window.toplevel).expect("untagged");
    window.client.roundtrip_blocking().expect("a round trip");
    let seen = Deadline::after(HOLD_SEEN);
    let end = Deadline::after(HOLD + TIMEOUT);
    let held = captured_pattern(&untagged(), &tone_mapped_capture());
    let pq_held = captured_pattern(&pq, &tone_mapped_capture());
    loop {
        let frame = capturer.frame();
        if frame == clipped {
            break;
        }
        assert!(!end.passed(), "no clipped capture in {:?}", end.timeout());
        let diff = frame.diff_at(&held, (0, 0));
        let pq_diff = frame.diff_at(&pq_held, (0, 0));
        assert!(
            diff.max <= 1 || pq_diff.max <= 1,
            "during the hold, a tone-mapped capture: {diff} (of the PQ window: {pq_diff})"
        );
    }
    assert!(
        seen.passed(),
        "clipped again before {HOLD_SEEN:?} of the hold had passed"
    );

    drop(capturer);
    drop(window);
    s.close_from_host();
}

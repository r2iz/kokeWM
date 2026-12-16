// SPDX-License-Identifier: GPL-3.0-or-later
//! The capture indicator on a nested kokewm (m6-plan X5, 4.6, 6.1's `nested_capture_indicator`,
//! 付録 C の C-25; judgment-log 81.1's J-4572): while a client captures kokeWM's output
//! (ext-image-copy-capture), the output's scanout (the buffer kokewm gives the host) shows the
//! red badge at its top-right corner, which the host's screen shows (grim of sway), while the
//! client's own capture of the output does not; kokewm logs the badge with the captures'
//! count, and once the capture's session ends the badge goes from the host's screen.
//!
//! The host is sway's 1920x1080 output at scale 1, and kokeWM's window fills it at (0, 0): the
//! badge's circle (24 across, 12 in from the top and the right; `app::capture::indicator`) is
//! centred at (1896, 24) of both.

use std::time::Duration;

use kokewm_core::testkit::client::CaptureFrameState;

use crate::artifacts::Artifacts;
use crate::deadline::poll;
use crate::image::RgbImage;
use crate::nested_session::{Host, NestedSession};
use crate::screen;
use crate::sway::HostRenderer;

/// The badge's middle, 24 in from the output's top-right corner.
const BADGE_IN: u32 = 24;
/// What kokewm logs (info) when the badge comes or goes.
const INDICATOR: &str = "capture indicator";
const SHOW_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);

/// Whether `[r, g, b]` is the badge's red (`app::headless`'s GPU test reads it so).
fn badge_red([r, g, b]: [u8; 3]) -> bool {
    r > 200 && g < 50 && b < 50
}

#[test]
fn nested_capture_indicator() {
    let mut s = NestedSession::start(
        Artifacts::new("nested_capture_indicator"),
        Host::full_hd(HostRenderer::Gles2, 1.0),
        &[],
    );
    let mut client = s.kokewm.connect();
    client.roundtrip_blocking().expect("a round trip");
    let output = client
        .output_names()
        .into_iter()
        .next()
        .expect("kokewm's output");

    let screen = screen::capture(&s.sway);
    let at = (screen.width() - BADGE_IN, BADGE_IN);
    assert!(
        !badge_red(screen.pixel(at.0, at.1)),
        "no badge while nothing captures"
    );

    let capture = client
        .capture_output(&output, false)
        .expect("a capture session");
    let told = poll(SHOW_TIMEOUT, POLL, || {
        client
            .roundtrip_blocking()
            .expect("the capture's connection");
        client
            .capture_constraints(capture)
            .filter(|k| k.dones > 0)
            .and_then(|k| k.size)
    });
    let (width, height) = told.expect("the session is told its buffers");
    let shows = |screen: &RgbImage| badge_red(screen.pixel(at.0, at.1));
    let badge = screen::wait_until(&s.sway, SHOW_TIMEOUT, shows);
    if let Err(last) = &badge {
        s.artifacts.write("no-badge.ppm", last.to_ppm());
    }
    assert!(
        badge.is_ok(),
        "the host's screen shows no badge while kokeWM's output is captured"
    );
    let logged = s
        .kokewm
        .log()
        .lines()
        .any(|l| l.contains(INDICATOR) && l.contains("shown=true") && l.contains("captures=1"));
    assert!(logged, "kokewm logs the badge with its capture");

    let frame = client
        .capture_frame(capture, width as i32, height as i32)
        .expect("a capture frame");
    let state = poll(SHOW_TIMEOUT, POLL, || {
        client
            .roundtrip_blocking()
            .expect("the capture's connection");
        client
            .capture_frame_state(frame)
            .filter(|state| *state != CaptureFrameState::Pending)
    });
    assert_eq!(state, Some(CaptureFrameState::Ready), "the capture's frame");
    let pixels = client
        .capture_frame_pixels(frame)
        .expect("the frame's buffer");
    let i = ((at.1 * width + at.0) * 4) as usize;
    let captured = [pixels[i + 2], pixels[i + 1], pixels[i]];
    assert!(
        !badge_red(captured),
        "the capture shows the badge: {captured:?} at {at:?}"
    );

    client.destroy_capture_frame(frame);
    client.destroy_capture(capture);
    client
        .roundtrip_blocking()
        .expect("the capture's connection");
    let gone = screen::wait_until(&s.sway, SHOW_TIMEOUT, |screen| !shows(screen));
    if let Err(last) = &gone {
        s.artifacts.write("badge-left.ppm", last.to_ppm());
    }
    assert!(gone.is_ok(), "the badge stays after the capture ended");
    let logged =
        s.kokewm.log().lines().any(|l| {
            l.contains(INDICATOR) && l.contains("shown=false") && l.contains("captures=0")
        });
    assert!(logged, "kokewm logs the badge's end");
    drop(client);
    s.close_from_host();
}

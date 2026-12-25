// SPDX-License-Identifier: GPL-3.0-or-later
//! Single-pixel buffers and the bell's flash in the headless mode on the real GPU (ADR-035):
//! a surface of one pixel is filled with its color at the size its viewport says, and again
//! when only the color changes; a flash is on the screen and in no capture, and once it ended
//! nothing is drawn.

use koke_gpu::testing::GpuTestEnv;
use koke_render::reference::Image8;

use super::shares::near;
use super::{Session, WINDOW};
use crate::testkit::client::CaptureFrameState;

const FULL: u32 = u32::MAX;

/// The pixels of the window's place on output 0 (its corner at the origin).
fn window_pixels(image: &Image8) -> impl Iterator<Item = [u8; 4]> + '_ {
    let (w, h) = (WINDOW.0 as u32, WINDOW.1 as u32);
    (0..h).flat_map(move |y| (0..w).map(move |x| image.rgba(x, y)))
}

#[test]
fn a_single_pixel_fills_its_viewport_on_the_gpu() {
    let env = GpuTestEnv::new("a_single_pixel_fills_its_viewport_on_the_gpu");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    client
        .set_viewport(toplevel, None, Some(WINDOW))
        .expect("a viewport");
    for (rgba, want) in [
        ([FULL, 0, 0, FULL], [255, 0, 0, 255]),
        ([0, FULL / 2, FULL, FULL], [0, 127, 255, 255]),
        // Over the black behind it.
        ([FULL / 2, 0, 0, FULL / 2], [127, 0, 0, 255]),
    ] {
        let before = s.app.stop.frames();
        let _pixel = client.attach_pixel(toplevel, rgba).expect("a pixel");
        s.until(&mut client, "the outputs show the color", |s, _| {
            s.app.stop.frames() > before && s.settled()
        });
        let screen = s.screen(0, &second);
        let wrong = window_pixels(&screen).find(|&got| !near(got, want));
        assert_eq!(wrong, None, "not {want:?}");
    }
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

#[test]
fn a_flash_of_the_bell_is_on_the_screen_alone_and_ends() {
    let env = GpuTestEnv::new("a_flash_of_the_bell_is_on_the_screen_alone_and_ends");
    let second = env.second_device();
    let mut s = Session::start(&env, &[]);
    let mut client = s.connect();
    let toplevel = s.map_white_window(&mut client);
    let marked = |image: &Image8| {
        window_pixels(image)
            .filter(|got| !near(*got, [255; 4]))
            .count()
    };
    assert_eq!(marked(&s.screen(0, &second)), 0, "all white before");
    let capture = client
        .capture_output("HEADLESS-1", false)
        .expect("a capture");
    client.ring_bell(Some(toplevel.into())).expect("a ring");
    // The band is 4 pixels wide inside the 64x48 window's edge.
    let band = 64 * 48 - 56 * 40;
    let shown = (0..200).any(|_| {
        s.iterate(Some(&mut client));
        marked(&s.screen(0, &second)) == band
    });
    assert!(shown, "the flash");
    let (w, h) = (320, 240);
    let frame = client.capture_frame(capture, w, h).expect("a frame");
    s.until(&mut client, "the capture is answered", |_, c| {
        c.capture_frame_state(frame) != Some(CaptureFrameState::Pending)
    });
    assert_eq!(
        client.capture_frame_state(frame),
        Some(CaptureFrameState::Ready)
    );
    assert!(marked(&s.screen(0, &second)) > 0, "captured meanwhile");
    let pixels = client.capture_frame_pixels(frame).expect("its pixels");
    let white = (0..WINDOW.1)
        .flat_map(|y| (0..WINDOW.0).map(move |x| (x, y)))
        .all(|at| super::shares::pixel_of(&pixels, w, at) == [255; 4]);
    assert!(white, "no capture shows it");

    // Not `settled` alone: while the flash is whole its frames change nothing, and the outputs
    // are settled between them.
    let ended = (0..1000).any(|_| {
        s.iterate(Some(&mut client));
        marked(&s.screen(0, &second)) == 0
    });
    assert!(ended, "nothing of it is left");
    s.until(&mut client, "the outputs settle", |s, _| s.settled());
    let quiet = s.app.stop.frames();
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(s.app.stop.frames(), quiet, "a quiet desktop draws nothing");
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The LUT a head's frames go through (ADR-048), in the TTY loop on the real GPU, read back
//! from the scanout buffers by an independent device: what the head shows and what a capture
//! of it, a mirror, its planes and its cursor get, while it shows HDR and after, across a lost
//! device and a new mode.

use std::sync::Arc;

use koke_color::Lut3;
use koke_geom::Point;
use koke_gpu::testing::{GpuTestEnv, SecondDevice, inject_loss_at_submission};
use koke_render::reference::Image8;
use koke_timing::{ClockEvent, FrameClock as _};
use smithay::backend::allocator::{Buffer as _, Fourcc};
use wayland_client::protocol::wl_shm;

use super::output_change::{DESK, DP2, DP4, mode, on};
use super::{MODE, Session};
use crate::app::control::BackendControl as _;
use crate::app::output_change::{
    HeadMode, HeadSettings, HeadWanted, HeadsBackend as _, HeadsChangeOutcome,
};
use crate::input::InputEvent;
use crate::output::configure::{ColorOverrides, DesiredColor, HeadId};
use crate::output::render_state::InvalidateReason;
use crate::testkit::client::{CaptureFrameState, ClientToplevel, ShmContents, TestClient};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::FakePlanes;
use crate::vk_smithay::testing::{read_image, read_image_10bit};

/// A LUT that moves every color far, black and white among them.
fn strong() -> Arc<Lut3> {
    let lut = Lut3::bake(17, |[r, g, b]| [1.0 - b * b, r.powf(0.7), 0.2 + 0.6 * g]);
    Arc::new(lut.expect("a LUT"))
}

/// Where nothing covers the black behind the windows.
const NOTHING: (u32, u32) = (317, 237);
/// What [`strong`] makes of black.
const BLACK: [u8; 3] = [255, 0, 51];

fn rgb(image: &Image8, x: u32, y: u32) -> [u8; 3] {
    let [r, g, b, _] = image.rgba(x, y);
    [r, g, b]
}

/// `shown` is `plain` through `lut`, within the GPU's one code.
fn assert_through(lut: &Lut3, plain: &Image8, shown: &Image8, what: &str) {
    assert_eq!((plain.width, plain.height), (shown.width, shown.height));
    for y in 0..plain.height {
        for x in 0..plain.width {
            let own = rgb(plain, x, y);
            let want = lut
                .apply(own.map(|v| f64::from(v) / 255.0))
                .map(|v| (v * 255.0).round() as u8);
            let got = rgb(shown, x, y);
            assert!(
                got.iter().zip(want).all(|(a, b)| a.abs_diff(b) <= 1),
                "{what}: ({x}, {y}) of {own:?} shows {got:?}, not {want:?}"
            );
        }
    }
}

impl Session {
    /// `head`'s frames go through `lut` from the next one on.
    fn show_through(&mut self, head: HeadId, lut: Option<Arc<Lut3>>) {
        self.app.heads.show_through(head, lut);
    }

    /// What `head` shows once it is idle.
    fn resting(&mut self, client: &mut TestClient, head: HeadId, second: &SecondDevice) -> Image8 {
        self.iterate(Some(client));
        self.until(client, "the heads are at rest", |s, _| {
            s.app.heads.ids().into_iter().all(|head| {
                let h = s.app.heads.get_mut(head).expect("a head");
                !h.output.presenter_mut().flip_pending() && !h.clock.has_work()
            })
        });
        self.picture(head, second)
    }

    /// What `head` shows (not kept: a buffer the test holds would outlive the exit).
    fn picture(&mut self, head: HeadId, second: &SecondDevice) -> Image8 {
        let buffer = self.chain_of(head).on_screen().expect("a frame");
        assert_eq!(buffer.format().code, Fourcc::Xrgb8888);
        read_image(second, &buffer)
    }

    /// A window of many colors, and one of a single color in front of it or beside it.
    fn show_windows(&mut self, client: &mut TestClient) -> ClientToplevel {
        let colors = client.create_toplevel().expect("a toplevel");
        let plain = client.create_toplevel().expect("a toplevel");
        self.until(client, "the toplevels are configured", |_, c| {
            c.is_configured(colors) && c.is_configured(plain)
        });
        let pattern = ShmContents::PatternIn(wl_shm::Format::Xrgb8888);
        client
            .ack_configure_and_attach_shm(colors, pattern)
            .expect("the buffer commit");
        let (width, height) = (60, 40);
        client
            .ack_configure_and_attach_shm(plain, ShmContents::White { width, height })
            .expect("the buffer commit");
        self.until(client, "the windows are mapped", |s, _| {
            s.app.runtime.state().windows().world().windows.len() == 2
        });
        plain
    }

    /// Iterates until `done` holds, and gives `head`'s picture at [`NOTHING`] in every frame
    /// it showed meanwhile.
    fn blacks_until(
        &mut self,
        client: &mut TestClient,
        head: HeadId,
        second: &SecondDevice,
        mut done: impl FnMut(&mut Session) -> bool,
    ) -> Vec<[u8; 3]> {
        let mut blacks = Vec::new();
        self.until(client, "the end of the frames to look at", |s, _| {
            if (s.app.heads.get(head)).is_some() && s.chain_of(head).on_screen().is_some() {
                let shown = s.picture(head, second);
                blacks.push(rgb(&shown, NOTHING.0, NOTHING.1));
            }
            done(s)
        });
        blacks
    }
}

/// Every pixel goes through the LUT in a frame drawn whole and in one drawn in part; another
/// LUT is a new frame, and without one the head shows the same bytes as before.
#[test]
fn a_heads_frames_go_through_its_lut() {
    let env = GpuTestEnv::new("a_heads_frames_go_through_its_lut");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let mut client = s.connect();
    let window = s.show_windows(&mut client);
    let plain = s.resting(&mut client, DP2, &second);

    s.show_through(DP2, Some(strong()));
    let shown = s.resting(&mut client, DP2, &second);
    assert_through(&strong(), &plain, &shown, "the whole frame");
    let queued = s.queued();
    s.show_through(DP2, Some(strong()));
    for _ in 0..20 {
        s.iterate(Some(&mut client));
    }
    assert_eq!(s.queued(), queued, "the same LUT draws nothing");

    client
        .fill(window, [40, 90, 200, 255], [10, 10, 20, 15])
        .expect("a part of a frame");
    let part = s.resting(&mut client, DP2, &second);
    s.show_through(DP2, None);
    let plain_part = s.resting(&mut client, DP2, &second);
    assert_through(&strong(), &plain_part, &part, "a part of the frame");
    assert_ne!(plain_part.bytes, plain.bytes, "the window changed");

    client
        .fill(window, [255; 4], [0, 0, 60, 40])
        .expect("a white frame");
    let again = s.resting(&mut client, DP2, &second);
    assert_eq!(again.bytes, plain.bytes, "its own colors");
    s.end();
}

/// A capture has the output's own colors, whether it rides on the head's frame or not.
#[test]
fn a_capture_of_a_corrected_head_is_not_corrected() {
    let env = GpuTestEnv::new("a_capture_of_a_corrected_head_is_not_corrected");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let mut client = s.connect();
    s.show_windows(&mut client);
    let plain = s.resting(&mut client, DP2, &second);
    s.show_through(DP2, Some(strong()));

    let mut grim = s.connect();
    let output = s.head().name.clone();
    let session = grim.capture_output(&output, false).expect("a session");
    s.until(&mut grim, "the session is told its buffers", |_, c| {
        c.capture_constraints(session).is_some_and(|k| k.dones > 0)
    });
    let frame = grim
        .capture_frame(session, MODE.0, MODE.1)
        .expect("a frame");
    s.until(&mut grim, "the frame is ready", |_, c| {
        c.capture_frame_state(frame) == Some(CaptureFrameState::Ready)
    });
    let pixels = grim.capture_frame_pixels(frame).expect("its pixels");
    for (i, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (i as u32 % plain.width, i as u32 / plain.width);
        let own = rgb(&plain, x, y);
        assert_eq!([pixel[2], pixel[1], pixel[0]], own, "({x}, {y})");
    }
    let shown = s.resting(&mut client, DP2, &second);
    assert_eq!(rgb(&shown, NOTHING.0, NOTHING.1), BLACK, "while it shows");
    s.end();
}

/// A client's buffer on the primary plane would show its own colors: it is composited while
/// the head has a LUT, and goes back on the plane after.
#[test]
fn a_corrected_head_scans_no_client_buffer_out() {
    let env = GpuTestEnv::new("a_corrected_head_scans_no_client_buffer_out");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    s.chain().set_planes(FakePlanes {
        primary: true,
        ..FakePlanes::default()
    });
    let mut client = s.connect();
    s.map_fullscreen_dmabuf(&mut client);
    let scanned_out = |s: &mut Session| !s.chain().on_screen_scanned_out().is_empty();
    s.until(&mut client, "the buffer is scanned out", |s, _| {
        scanned_out(s)
    });

    s.show_through(DP2, Some(strong()));
    s.until(&mut client, "the head composites", |s, _| !scanned_out(s));
    let shown = s.resting(&mut client, DP2, &second);
    assert!(!scanned_out(&mut s));
    let black = Image8 {
        bytes: vec![0; shown.bytes.len()],
        ..shown.clone()
    };
    assert_through(&strong(), &black, &shown, "the buffer, zeroed");

    s.show_through(DP2, None);
    s.until(&mut client, "the buffer is scanned out again", |s, _| {
        scanned_out(s)
    });
    s.settle(&mut client);
    s.end();
}

/// The cursor stays on its plane, whose pixels `app::output_planes` corrects; one drawn in the
/// frame goes through the LUT with it.
#[test]
fn the_cursor_of_a_corrected_head_is_on_its_plane_or_in_the_frame() {
    let env = GpuTestEnv::new("the_cursor_of_a_corrected_head_is_on_its_plane_or_in_the_frame");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let theme = Box::new(FakeCursorTheme::with(&[]));
    s.app.runtime.state_mut().use_cursor_images(theme, 24);
    let output = s.head().id;
    s.app.on_input(InputEvent::PointerMotionAbsolute {
        output,
        at: Point::new(100.0, 80.0),
        time_us: 1_000,
    });
    let mut client = s.connect();
    let drawn = s.resting(&mut client, DP2, &second);
    assert_eq!(s.chain().on_screen_cursor(), None);
    s.show_through(DP2, Some(strong()));
    let shown = s.resting(&mut client, DP2, &second);
    assert_through(&strong(), &drawn, &shown, "a cursor in the frame");

    s.chain().set_planes(FakePlanes {
        cursor: true,
        ..FakePlanes::default()
    });
    s.app.on_input(InputEvent::PointerMotionAbsolute {
        output,
        at: Point::new(120.0, 80.0),
        time_us: 2_000,
    });
    s.until(&mut client, "the cursor is on its plane", |s, _| {
        s.chain().on_screen_cursor().is_some()
    });
    let shown = s.resting(&mut client, DP2, &second);
    let nothing = Image8 {
        bytes: vec![0; shown.bytes.len()],
        ..shown.clone()
    };
    assert_through(&strong(), &nothing, &shown, "a frame without its cursor");
    s.end();
}

/// Decision of ADR-048: HDR shows its colors as they are, and SDR goes through the LUT again.
#[test]
fn an_hdr_head_keeps_its_lut_for_sdr() {
    let env = GpuTestEnv::new("an_hdr_head_keeps_its_lut_for_sdr");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let mut client = s.connect();
    s.show_windows(&mut client);
    let plain = s.resting(&mut client, DP2, &second);
    s.show_through(DP2, Some(strong()));
    s.resting(&mut client, DP2, &second);

    let color = DesiredColor::Hdr(ColorOverrides::default());
    s.app.set_color(DP2, color).expect("DP-2 takes HDR");
    s.until(&mut client, "HDR shows", |s, _| {
        !s.head().hdr.held() && s.screen_format() == Fourcc::Xrgb2101010
    });
    s.settle(&mut client);
    let encode = *s.head().output.encode();
    assert!(encode.pq().is_some());
    let buffer = s.chain().on_screen().expect("a frame");
    let shown = read_image_10bit(&second, &buffer);
    drop(buffer);
    let (x, y) = NOTHING;
    assert_eq!(&shown.rgba(x, y)[..3], &[0, 0, 0], "HDR's own black");

    let sdr = DesiredColor::Sdr;
    s.app.set_color(DP2, sdr).expect("DP-2 takes SDR");
    s.until(&mut client, "SDR shows", |s, _| {
        !s.head().hdr.held() && s.screen_format() == Fourcc::Xrgb8888
    });
    let shown = s.resting(&mut client, DP2, &second);
    assert_through(&strong(), &plain, &shown, "back in SDR");
    s.end();
}

/// The LUT's image is of its device: the first frame of the next device has one too.
#[test]
fn no_frame_after_a_lost_device_is_uncorrected() {
    let env = GpuTestEnv::new("no_frame_after_a_lost_device_is_uncorrected");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame_alone();
    let mut client = s.connect();
    s.show_windows(&mut client);
    let plain = s.resting(&mut client, DP2, &second);
    s.show_through(DP2, Some(strong()));
    s.resting(&mut client, DP2, &second);

    let before = s.app.runtime.renderer_mut().gpu().epoch();
    inject_loss_at_submission(s.app.runtime.renderer_mut().gpu(), 1);
    let queued = s.queued();
    let now = s.app.runtime.now();
    let h = s.head();
    h.output
        .invalidate_render_state(InvalidateReason::RenderError);
    let decision = h.clock.handle(ClockEvent::Damage, now);
    s.app.apply(DP2, decision);
    let blacks = s.blacks_until(&mut client, DP2, &second, |s| {
        let rebuilt = s.app.runtime.renderer_mut().gpu().epoch() != before;
        rebuilt && s.queued() > queued && !s.flip_pending()
    });
    assert!(blacks.iter().all(|&black| black == BLACK), "{blacks:?}");
    let shown = s.resting(&mut client, DP2, &second);
    assert_through(&strong(), &plain, &shown, "on the new device");
    s.end();
}

/// A head driven anew in another mode shows its first frame through its LUT, and the other
/// head, without one, its own colors.
#[test]
fn a_head_starts_in_a_new_mode_with_its_lut() {
    let env = GpuTestEnv::new("a_head_starts_in_a_new_mode_with_its_lut");
    let second = env.second_device();
    let (mut s, _dir) = on(DESK);
    let mut client = s.connect();
    s.show_through(DP4, Some(strong()));
    let shown = s.resting(&mut client, DP4, &second);
    assert_eq!(rgb(&shown, NOTHING.0, NOTHING.1), BLACK);

    let other = HeadWanted::Enabled(HeadSettings {
        mode: Some(HeadMode::Listed(mode(640, 480, 60_000))),
        ..HeadSettings::default()
    });
    let change = s.heads_change(&[(DP4, other)]);
    let outcome = s.app.change_heads(&change);
    assert!(
        matches!(outcome, HeadsChangeOutcome::Applied),
        "{outcome:?}"
    );
    let blacks = s.blacks_until(&mut client, DP4, &second, |s| {
        let presenter = s.app.heads.get(DP4).expect("DP-4").output.presenter();
        !presenter.flip_pending()
    });
    assert!(!blacks.is_empty());
    assert!(blacks.iter().all(|&black| black == BLACK), "{blacks:?}");
    let shown = s.resting(&mut client, DP4, &second);
    assert_eq!((shown.width, shown.height), (640, 480));
    assert_eq!(rgb(&shown, NOTHING.0, NOTHING.1), BLACK);
    let other = s.picture(DP2, &second);
    assert_eq!(rgb(&other, NOTHING.0, NOTHING.1), [0; 3]);
    s.end();
}

/// A mirror composes its source's picture anew: the source's LUT is not on it, and its own is.
#[test]
fn a_mirror_goes_through_its_own_lut_alone() {
    let env = GpuTestEnv::new("a_mirror_goes_through_its_own_lut_alone");
    let second = env.second_device();
    let (mut s, _dir) = super::mirror::mirrored();
    let mut client = s.connect();
    s.show_windows(&mut client);
    let source = s.resting(&mut client, DP2, &second);
    let mirror = s.resting(&mut client, DP4, &second);

    s.show_through(DP2, Some(strong()));
    let shown = s.resting(&mut client, DP2, &second);
    assert_through(&strong(), &source, &shown, "the source");
    let shown = s.picture(DP4, &second);
    assert_eq!(shown.bytes, mirror.bytes, "the mirror of a corrected head");

    s.show_through(DP2, None);
    s.show_through(DP4, Some(strong()));
    let shown = s.resting(&mut client, DP4, &second);
    assert_through(&strong(), &mirror, &shown, "a corrected mirror");
    let shown = s.picture(DP2, &second);
    assert_eq!(shown.bytes, source.bytes, "its source");
    s.end();
}

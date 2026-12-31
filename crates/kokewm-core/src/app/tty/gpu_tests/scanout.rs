// SPDX-License-Identifier: GPL-3.0-or-later
//! m5a-plan D3 in the TTY loop (ADR-028 decisions 5, 7, 9, 10, 12, 13): a fullscreen client's
//! dmabuf of the output's size goes to the primary plane of the head's chain, its frames do
//! no GPU work, the head holds the buffer until a later flip replaces it, and its surface's
//! presentation feedback says `ZERO_COPY`; an image-copy session of the output composites
//! the next frame (the buffer retires at its flip) until the session goes. A head powered
//! off while the session is paused lets its holds go when the activation turns its CRTC off.
//! `config.toml`'s `[scanout]` and `[cursor] plane` switch the planes from the next frame,
//! through a real reload too (cp-m5a-4-review G3-2). While anything captures, the capture
//! indicator's badge stops the head's planes (m6-plan 4.12, X5).

use std::fs;
use std::path::Path;
use std::time::Duration;

use koke_geom::Point;
use koke_gpu::testing::GpuSlot;
use koke_ipc::{ErrorCode, Request, Response, Value};
use smithay::backend::allocator::{Allocator as _, Fourcc, Modifier};
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;

use super::{MODE, Session};
use crate::app::control::BackendControl as _;
use crate::app::ipc::answer;
use crate::app::nested::host_allocator_on;
use crate::app::scanout_holds::HoldState;
use crate::config::{Config, ScanoutConfig};
use crate::input::InputEvent;
use crate::output::PlaneFlags;
use crate::output::configure::{HeadId, Power};
use crate::testkit::client::{
    ClientSubsurface, ClientToplevel, DmabufCreate, DmabufSpec, DmabufSpecPlane, FeedbackEvent,
    TestClient,
};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::FakePlanes;
use crate::testkit::log_capture::capture;

impl Session {
    /// A dmabuf of the output's mode (LINEAR XRGB8888) from the GPU's render node, created
    /// by `client`.
    pub(super) fn fullscreen_dmabuf(
        &mut self,
        client: &mut TestClient,
    ) -> crate::testkit::client::ClientBuffer {
        self.dmabuf(client, Fourcc::Xrgb8888, MODE)
    }

    /// A LINEAR dmabuf of `fourcc` and `(w, h)` from the GPU's render node, created by
    /// `client`.
    pub(super) fn dmabuf(
        &mut self,
        client: &mut TestClient,
        fourcc: Fourcc,
        (w, h): (i32, i32),
    ) -> crate::testkit::client::ClientBuffer {
        let gpu = self.app.runtime.renderer_mut().gpu();
        let node = gpu.info().render_node;
        let modifier = Modifier::from(
            koke_gpu::testing::render_modifier(
                gpu,
                crate::vk_smithay::formats::fourcc_to_gpu(fourcc),
            )
            .0,
        );
        let mut allocator = host_allocator_on(node).expect("an allocator");
        let dmabuf = allocator
            .create_buffer(
                u32::try_from(w).expect("a width"),
                u32::try_from(h).expect("a height"),
                fourcc,
                &[modifier],
            )
            .expect("a dmabuf");
        let fd = dmabuf
            .handles()
            .next()
            .expect("a plane")
            .try_clone_to_owned()
            .expect("the plane's fd");
        let spec = DmabufSpec {
            width: w,
            height: h,
            fourcc: fourcc as u32,
            modifier: u64::from(modifier),
            planes: vec![DmabufSpecPlane {
                fd,
                offset: dmabuf.offsets().next().expect("an offset"),
                stride: dmabuf.strides().next().expect("a stride"),
            }],
        };
        client
            .create_dmabuf_with(spec, DmabufCreate::Immediate)
            .expect("a dmabuf buffer")
    }

    /// A fullscreen window of `client` showing a dmabuf of the output's size, whose next
    /// commit asks for a presentation feedback.
    pub(super) fn map_fullscreen_dmabuf(
        &mut self,
        client: &mut TestClient,
    ) -> (ClientToplevel, crate::testkit::client::ClientFeedback) {
        let toplevel = client.create_toplevel().expect("a toplevel");
        client.set_fullscreen(toplevel).expect("fullscreen");
        self.until(client, "the toplevel is configured fullscreen", |_, c| {
            c.last_configure(toplevel).is_some_and(|c| c.fullscreen)
        });
        let buffer = self.fullscreen_dmabuf(client);
        let feedback = client
            .request_presentation_feedback(toplevel)
            .expect("a feedback");
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("the buffer commit");
        (toplevel, feedback)
    }

    /// The states of the one head's holds.
    pub(super) fn holds(&mut self) -> Vec<HoldState> {
        self.head()
            .planes
            .holds()
            .holds()
            .map(|(_, state, _)| state)
            .collect()
    }

    /// Writes `text` as `config.toml` in `dir`, the session's configuration directory, and
    /// reloads it as kokectl's `config reload` does: kokeWM's answer.
    fn reload_config_as(&mut self, dir: &Path, text: &str) -> Response {
        fs::write(dir.join("config.toml"), text).expect("written");
        answer(&mut self.app, Request::ConfigReload)
    }

    /// The window shows a new dmabuf of the output's size, and the frame that shows it is
    /// queued (its flip pending: `auto_flip` is off).
    fn queue_a_new_buffer(&mut self, client: &mut TestClient, toplevel: ClientToplevel) {
        assert!(!self.auto_flip);
        let queued = self.queued();
        let next = self.fullscreen_dmabuf(client);
        client
            .attach_buffer(toplevel, next)
            .expect("a buffer commit");
        self.until(client, "the new buffer's frame is queued", |s, _| {
            s.queued() > queued
        });
        assert!(self.flip_pending());
    }

    /// The video subsurface shows a second's worth of new frames (a video's rate).
    fn play(&mut self, client: &mut TestClient, video: ClientSubsurface) {
        for _ in 0..24 {
            let frame = self.dmabuf(client, Fourcc::Xrgb8888, (64, 48));
            client
                .attach_subsurface_buffer(video, frame)
                .expect("a video frame");
        }
    }

    /// The pointer moves to `x` on the one head's output, and a frame drawn after it is on
    /// the screen, with nothing left to draw.
    fn point_to(&mut self, client: &mut TestClient, x: f64) {
        let output = self.head().id;
        let queued = self.queued();
        self.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(x, 100.0),
            time_us: 1_000,
        });
        self.until(client, "a frame with the cursor there is queued", |s, _| {
            s.queued() > queued
        });
        self.settle(client);
    }
}

/// A configuration directory with `text` as its `config.toml`.
fn config_dir(text: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("config.toml"), text).expect("written");
    dir
}

/// D3 on the TTY path: scanned out, held, `ZERO_COPY`; a capture composites the next frame
/// (a new path: its flip retires the hold) and its end scans the buffer out again.
#[test]
fn a_fullscreen_dmabuf_is_scanned_out_held_and_a_capture_composites_it_again() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: false,
    });
    let mut client = s.connect();
    let (toplevel, feedback) = s.map_fullscreen_dmabuf(&mut client);

    s.until(&mut client, "the window's buffer is scanned out", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.settle(&mut client);
    let last = s
        .head()
        .output
        .presenter_mut()
        .last_queued()
        .expect("a frame");
    assert_eq!(
        last.frame.gpu_work, None,
        "the scanout frame is no GPU work"
    );
    assert!(
        matches!(s.holds()[..], [HoldState::OnScreen(_)]),
        "{:?}",
        s.holds()
    );
    s.until(&mut client, "the feedback is presented", |_, c| {
        c.feedback_event(feedback).is_some()
    });
    match client.feedback_event(feedback) {
        Some(FeedbackEvent::Presented(presented)) => {
            assert_ne!(presented.flags & Kind::ZeroCopy.bits(), 0, "{presented:?}");
        }
        other => panic!("not presented: {other:?}"),
    }

    let mut grim = s.connect();
    let output = s.head().name.clone();
    let session = grim.capture_output(&output, false).expect("a session");
    s.until(&mut grim, "the session is told its buffers", |_, c| {
        c.capture_constraints(session).is_some_and(|k| k.dones > 0)
    });
    // The next frame (the client's next buffer) is composited while the session lives.
    let next = s.fullscreen_dmabuf(&mut client);
    client
        .attach_buffer(toplevel, next)
        .expect("a buffer commit");
    s.until(
        &mut client,
        "a composited frame replaced the buffer",
        |s, _| s.chain().on_screen_scanned_out().is_empty() && !s.flip_pending(),
    );
    assert_eq!(
        s.holds(),
        [],
        "the composited frame's flip retired the hold"
    );
    assert!(s.chain().on_screen().is_some(), "a swapchain buffer shows");

    grim.destroy_capture(session);
    s.until(&mut grim, "the session is gone", |s, _| {
        let id = s.head().id;
        s.app.runtime.state().capture_on_output(id) == crate::output::planes::Capture::None
    });
    let next = s.fullscreen_dmabuf(&mut client);
    client
        .attach_buffer(toplevel, next)
        .expect("a buffer commit");
    s.until(&mut client, "the buffer is scanned out again", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.end();
}

/// m6-plan 4.12 and m5a-tables 1.2 row 2' (X5): while anything captures, the head shows
/// the capture indicator's badge and scans no client buffer out, not even one far from the
/// badge. A player's video on an overlay plane (m5a-plan D5) away from the badge's corner:
/// a capture of the window, which rides on no head's frames, composites the head's next
/// frame while it lives, and its end puts the video on its plane again; with
/// `[capture] indicator = "none"` the same capture leaves the video on its plane.
#[test]
fn a_windows_capture_composites_the_head_while_the_indicator_shows() {
    for (config, badge) in [("", true), ("[capture]\nindicator = \"none\"\n", false)] {
        let _slot = GpuSlot::acquire();
        let dir = config_dir(config);
        let mut s = Session::start(&["--config-dir", dir.path().to_str().expect("UTF-8")]);
        s.first_frame();
        s.chain().set_planes(FakePlanes {
            primary: true,
            overlays: 1,
            cursor: false,
        });
        let mut client = s.connect();
        let toplevel = client.create_toplevel().expect("a toplevel");
        client.set_fullscreen(toplevel).expect("fullscreen");
        s.until(
            &mut client,
            "the toplevel is configured fullscreen",
            |_, c| c.last_configure(toplevel).is_some_and(|c| c.fullscreen),
        );
        let root = s.dmabuf(&mut client, Fourcc::Argb8888, MODE);
        client
            .ack_configure_and_attach_buffer(toplevel, root)
            .expect("the window's buffer");
        let video = client
            .create_subsurface(toplevel, (16, 16))
            .expect("a subsurface");
        client.commit(toplevel).expect("the parent's commit");
        s.play(&mut client, video);
        s.until(&mut client, "the video is on an overlay plane", |s, _| {
            !s.chain().on_screen_scanned_out().is_empty()
        });
        s.settle(&mut client);

        let mut lister = s.connect();
        lister.bind_toplevel_list().expect("the toplevel list");
        s.until(&mut lister, "the list shows the window", |_, c| {
            c.foreign_toplevels().len() == 1
        });
        let session = lister.capture_foreign_toplevel(0).expect("a session");
        s.until(&mut lister, "the session is told its buffers", |_, c| {
            c.capture_constraints(session).is_some_and(|k| k.dones > 0)
        });
        let id = s.head().id;
        assert_eq!(
            s.app.runtime.state().capture_on_output(id),
            crate::output::planes::Capture::None,
            "no capture rides on the head's frames"
        );
        s.play(&mut client, video);
        if badge {
            s.until(
                &mut client,
                "a composited frame replaced the overlay",
                |s, _| s.chain().on_screen_scanned_out().is_empty() && !s.flip_pending(),
            );
            assert!(s.app.runtime.state().scene_indicator(id).is_some());
            assert_eq!(
                s.holds(),
                [],
                "the composited frame's flip retired the hold"
            );
        } else {
            s.settle(&mut client);
            assert!(s.app.runtime.state().scene_indicator(id).is_none());
            assert!(
                !s.chain().on_screen_scanned_out().is_empty(),
                "the video stays on its plane without the badge"
            );
        }

        lister.destroy_capture(session);
        s.until(&mut lister, "the session is gone", |s, _| {
            s.app.runtime.state().captures_running() == 0
        });
        s.play(&mut client, video);
        s.until(&mut client, "the video is on its plane again", |s, _| {
            !s.chain().on_screen_scanned_out().is_empty()
        });
        assert!(s.app.runtime.state().scene_indicator(id).is_none());
        s.end();
    }
}

/// `config.toml`'s `[scanout] direct = false` (m5a-plan 3 の 4, J-1947) reaches the TTY's
/// frames: the fullscreen dmabuf the default configuration scans out is composited, nothing
/// is held; a reload back to the default scans it out again from the next frame.
#[test]
fn the_configurations_direct_switch_reaches_the_ttys_frames() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: false,
    });
    s.app.runtime.state_mut().use_config(Config {
        scanout: ScanoutConfig {
            direct: false,
            ..ScanoutConfig::default()
        },
        ..Config::default()
    });
    let mut client = s.connect();
    let (toplevel, _feedback) = s.map_fullscreen_dmabuf(&mut client);
    s.settle(&mut client);
    for _ in 0..3 {
        let next = s.fullscreen_dmabuf(&mut client);
        client
            .attach_buffer(toplevel, next)
            .expect("a buffer commit");
        s.settle(&mut client);
        assert!(
            s.chain().on_screen_scanned_out().is_empty(),
            "nothing is scanned out with direct = false"
        );
        assert_eq!(s.holds(), [], "nothing is held");
    }

    s.app.runtime.state_mut().use_config(Config::default());
    let next = s.fullscreen_dmabuf(&mut client);
    client
        .attach_buffer(toplevel, next)
        .expect("a buffer commit");
    s.until(
        &mut client,
        "the buffer is scanned out after the reload",
        |s, _| !s.chain().on_screen_scanned_out().is_empty(),
    );
    s.end();
}

/// cp-m5a-4-review G3-2 (J-2184): `[scanout] direct` switched while the window's buffer is
/// scanned out, through a real reload of `config.toml` (kokectl's `config reload`): off, the
/// next frame is composited and the buffer on screen stays held until that frame's flip;
/// a value the configuration refuses keeps the current switch (off); the key left out is
/// the default (on), and the window's next buffer is scanned out again.
#[test]
fn a_reload_switches_direct_scanout_off_and_on_while_a_buffer_is_scanned_out() {
    let _slot = GpuSlot::acquire();
    let dir = config_dir("");
    let mut s = Session::start(&["--config-dir", dir.path().to_str().expect("UTF-8")]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: false,
    });
    let mut client = s.connect();
    let (toplevel, _feedback) = s.map_fullscreen_dmabuf(&mut client);
    s.until(&mut client, "the window's buffer is scanned out", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.settle(&mut client);
    let held = s.holds();
    assert!(matches!(held[..], [HoldState::OnScreen(_)]), "{held:?}");

    let off = s.reload_config_as(dir.path(), "[scanout]\ndirect = false\n");
    assert_eq!(off, Response::Ok(Value::Null));
    s.auto_flip = false;
    s.queue_a_new_buffer(&mut client, toplevel);
    let queued = s.chain().queued_planes().last().cloned().expect("a frame");
    assert_eq!(queued.primary, None, "composited: {queued:?}");
    assert_eq!(
        s.holds(),
        held,
        "the buffer on screen is held until the flip"
    );
    s.flip();
    assert_eq!(
        s.holds(),
        [],
        "the composited frame's flip retired the hold"
    );
    s.auto_flip = true;
    s.settle(&mut client);

    let refused = s.reload_config_as(dir.path(), "[scanout]\ndirect = \"maybe\"\n");
    assert!(
        matches!(
            refused,
            Response::Error {
                code: ErrorCode::Refused,
                ..
            }
        ),
        "{refused:?}"
    );
    for _ in 0..2 {
        let next = s.fullscreen_dmabuf(&mut client);
        client
            .attach_buffer(toplevel, next)
            .expect("a buffer commit");
        s.settle(&mut client);
        assert!(
            s.chain().on_screen_scanned_out().is_empty(),
            "the current switch (off) stays"
        );
        assert_eq!(s.holds(), []);
    }

    let default = s.reload_config_as(dir.path(), "[scanout]\n");
    assert_eq!(default, Response::Ok(Value::Null));
    let next = s.fullscreen_dmabuf(&mut client);
    client
        .attach_buffer(toplevel, next)
        .expect("a buffer commit");
    s.until(
        &mut client,
        "the buffer is scanned out with the default",
        |s, _| !s.chain().on_screen_scanned_out().is_empty(),
    );
    s.end();
}

/// cp-m5a-4-review G3-2: `[scanout] overlay` and `[cursor] plane` switched off and on again
/// through real reloads of `config.toml`, while a video is on an overlay plane and the
/// cursor on its plane: off, the next frames composite both, and the overlay's buffer
/// retires at the flip; on again, the video's next frames and the cursor take their planes
/// again.
#[test]
fn a_reload_switches_the_overlay_and_the_cursor_plane_off_and_on() {
    let _slot = GpuSlot::acquire();
    let dir = config_dir("");
    let mut s = Session::start(&["--config-dir", dir.path().to_str().expect("UTF-8")]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 1,
        cursor: true,
    });
    s.app
        .runtime
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&[])), 24);
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    client.set_fullscreen(toplevel).expect("fullscreen");
    s.until(
        &mut client,
        "the toplevel is configured fullscreen",
        |_, c| c.last_configure(toplevel).is_some_and(|c| c.fullscreen),
    );
    let root = s.dmabuf(&mut client, Fourcc::Argb8888, MODE);
    client
        .ack_configure_and_attach_buffer(toplevel, root)
        .expect("the window's buffer");
    let video = client
        .create_subsurface(toplevel, (16, 16))
        .expect("a subsurface");
    client.commit(toplevel).expect("the parent's commit");
    s.play(&mut client, video);
    s.until(&mut client, "the video is on an overlay plane", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.point_to(&mut client, 50.0);
    let planes = s.chain().queued_planes().last().cloned();
    assert!(
        !s.chain().on_screen_scanned_out().is_empty(),
        "the premise: {planes:?}"
    );
    assert!(
        s.chain().on_screen_cursor().is_some(),
        "the premise: {planes:?}"
    );

    for (round, x) in [(1, 60.0), (2, 70.0)] {
        let off = s.reload_config_as(
            dir.path(),
            "[scanout]\noverlay = false\n\n[cursor]\nplane = false\n",
        );
        assert_eq!(off, Response::Ok(Value::Null), "round {round}");
        s.play(&mut client, video);
        s.point_to(&mut client, x);
        assert!(
            s.chain().on_screen_scanned_out().is_empty(),
            "round {round}: the video composited"
        );
        assert_eq!(s.holds(), [], "round {round}: retired at the flip");
        assert!(
            s.chain().on_screen_cursor().is_none(),
            "round {round}: the cursor composited"
        );

        let on = s.reload_config_as(dir.path(), "[scanout]\n\n[cursor]\n");
        assert_eq!(on, Response::Ok(Value::Null), "round {round}");
        s.play(&mut client, video);
        s.until(
            &mut client,
            "the video is on an overlay plane again",
            |s, _| !s.chain().on_screen_scanned_out().is_empty(),
        );
        s.point_to(&mut client, x + 5.0);
        assert!(
            s.chain().on_screen_cursor().is_some(),
            "round {round}: the cursor on its plane again"
        );
    }
    s.end();
}

/// m5a-tables 3.2 (H-E8): a head powered off while the session is paused keeps what its
/// planes hold (no commit turned its CRTC off yet) until the activation turns the CRTC off;
/// then every hold retires.
#[test]
fn a_head_powered_off_while_paused_lets_its_holds_go_at_the_activation() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: false,
    });
    let mut client = s.connect();
    let _shown = s.map_fullscreen_dmabuf(&mut client);
    s.until(&mut client, "the window's buffer is scanned out", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.settle(&mut client);
    assert!(
        matches!(s.holds()[..], [HoldState::OnScreen(_)]),
        "{:?}",
        s.holds()
    );

    s.pause();
    s.iterate(Some(&mut client));
    s.app
        .set_power(HeadId(dp2::CONNECTOR), Power::Off)
        .expect("powered off while paused");
    assert!(
        matches!(s.holds()[..], [HoldState::OnScreen(_)]),
        "no commit turned the CRTC off yet: {:?}",
        s.holds()
    );
    s.activate();
    s.run_for(Duration::from_millis(100));

    assert_eq!(s.holds(), [], "the activation turned the CRTC off");
    s.end();
}

/// m5a-plan D5 on the TTY path: a player's fullscreen window whose own buffer has alpha and
/// no opaque region (no primary candidate) and a video subsurface whose buffers come at a
/// video's rate: the head's chain scans the video out on an overlay plane over the
/// composited window, and holds its buffer; when it stops being offered (a capture) the
/// next frame composites it and its flip retires the hold.
#[test]
fn a_video_subsurface_is_scanned_out_on_an_overlay_plane_of_the_head() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 1,
        cursor: false,
    });
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    client.set_fullscreen(toplevel).expect("fullscreen");
    s.until(
        &mut client,
        "the toplevel is configured fullscreen",
        |_, c| c.last_configure(toplevel).is_some_and(|c| c.fullscreen),
    );
    let root = s.dmabuf(&mut client, Fourcc::Argb8888, MODE);
    client
        .ack_configure_and_attach_buffer(toplevel, root)
        .expect("the window's buffer");
    let video = client
        .create_subsurface(toplevel, (16, 16))
        .expect("a subsurface");
    client.commit(toplevel).expect("the parent's commit");
    for _ in 0..24 {
        let frame = s.dmabuf(&mut client, Fourcc::Xrgb8888, (64, 48));
        client
            .attach_subsurface_buffer(video, frame)
            .expect("a video frame");
    }

    s.until(&mut client, "the video is on an overlay plane", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.settle(&mut client);
    assert!(
        s.chain().on_screen().is_some(),
        "the window composited under it"
    );
    assert!(
        matches!(s.holds()[..], [HoldState::OnScreen(_)]),
        "{:?}",
        s.holds()
    );

    let mut grim = s.connect();
    let output = s.head().name.clone();
    let session = grim.capture_output(&output, false).expect("a session");
    s.until(&mut grim, "the session is told its buffers", |_, c| {
        c.capture_constraints(session).is_some_and(|k| k.dones > 0)
    });
    let frame = s.dmabuf(&mut client, Fourcc::Xrgb8888, (64, 48));
    client
        .attach_subsurface_buffer(video, frame)
        .expect("a video frame");
    s.until(
        &mut client,
        "a composited frame replaced the overlay",
        |s, _| s.chain().on_screen_scanned_out().is_empty() && !s.flip_pending(),
    );
    assert_eq!(
        s.holds(),
        [],
        "the composited frame's flip retired the hold"
    );
    grim.destroy_capture(session);
    s.end();
}

/// judgment-log 143.3 (the UHD 620's and the Arc's stop; the plan review's MAJOR-2 and
/// MAJOR-3): a player's window whose own buffer has alpha and an XRGB8888 video subsurface (no
/// alpha: opaque) at a video's rate. Once the head's chain scans the video out on an overlay
/// plane, a new path that invalidates the render state, the video's next frame redraws the
/// unknown scene in full through the Vulkan renderer and its coverage check, with Smithay's
/// stand-in of the video in front of the window: it is queued with the video still on its
/// overlay, drawn with the planes allowed, and no present fails. Before Smithay patch 17 the
/// stand-in drew nothing, that frame failed (IncompleteSceneRepair) and the next one was
/// composited (judgment-log 143.2's safety net).
#[test]
fn an_opaque_video_on_an_overlay_plane_stays_there_through_the_full_redraw() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 1,
        cursor: false,
    });
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    client.set_fullscreen(toplevel).expect("fullscreen");
    s.until(
        &mut client,
        "the toplevel is configured fullscreen",
        |_, c| c.last_configure(toplevel).is_some_and(|c| c.fullscreen),
    );
    let root = s.dmabuf(&mut client, Fourcc::Argb8888, MODE);
    client
        .ack_configure_and_attach_buffer(toplevel, root)
        .expect("the window's buffer");
    let video = client
        .create_subsurface(toplevel, (16, 16))
        .expect("a subsurface");
    client.commit(toplevel).expect("the parent's commit");
    s.settle(&mut client);

    let (taken_at, log) = capture(|| {
        s.play(&mut client, video);
        s.until(&mut client, "the video is on an overlay plane", |s, _| {
            !s.chain().on_screen_scanned_out().is_empty()
        });
        let taken_at = s.chain().drawn_flags().len();
        for n in 1..=3 {
            let queued = s.queued();
            let frame = s.dmabuf(&mut client, Fourcc::Xrgb8888, (64, 48));
            client
                .attach_subsurface_buffer(video, frame)
                .expect("a video frame");
            s.until(
                &mut client,
                &format!("the video's frame {n} after the take is on the screen"),
                |s, _| s.queued() > queued && !s.flip_pending(),
            );
        }
        taken_at
    });

    assert_eq!(
        log.lines("rendering a frame failed; the next frame is composited and redrawn in full"),
        Vec::<&crate::testkit::log_capture::LoggedEvent>::new(),
        "no present failed"
    );
    assert_eq!(log.lines("presenting a frame failed; retrying").len(), 0);
    let composited: Vec<usize> = s.chain().drawn_flags()[taken_at..]
        .iter()
        .enumerate()
        .filter(|(_, flags)| **flags == PlaneFlags::COMPOSITE)
        .map(|(n, _)| n)
        .collect();
    assert_eq!(composited, Vec::<usize>::new(), "no draw composited");
    let planes = s.chain().queued_planes().last().cloned().expect("queued");
    assert_eq!(
        planes.overlays.len(),
        1,
        "the video on its overlay: {planes:?}"
    );
    assert!(
        !s.chain().on_screen_scanned_out().is_empty(),
        "the video on its overlay on the screen"
    );
    s.end();
}

/// m6-plan 4.6 and 4.12 (CP-M6-4: appendix C's C-14, the screenshot's half): while a pick
/// shows its cover, which is drawn on the composited scanout alone (`elements::scanout`), the
/// head scans no client buffer out, not even a new one; once the pick ends, the window's
/// next buffer is scanned out again.
#[test]
fn a_picks_cover_composites_the_head_until_the_pick_ends() {
    use koke_dbus::mutter::{PickId, PickKind, PickRequest};
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 0,
        cursor: false,
    });
    let mut client = s.connect();
    let (toplevel, _feedback) = s.map_fullscreen_dmabuf(&mut client);
    s.until(&mut client, "the window's buffer is scanned out", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.settle(&mut client);

    let (answer, reply) = koke_dbus::Reply::channel();
    s.app.runtime.state_mut().begin_pick(
        PickRequest {
            id: PickId::from_raw(1),
            kind: PickKind::Screenshot,
        },
        answer,
    );
    s.until(&mut client, "a composited frame shows the cover", |s, _| {
        s.app.runtime.state().screenshot_owns_input()
            && s.chain().on_screen_scanned_out().is_empty()
            && !s.flip_pending()
    });
    assert!(s.chain().on_screen().is_some(), "a swapchain buffer shows");
    let next = s.fullscreen_dmabuf(&mut client);
    client
        .attach_buffer(toplevel, next)
        .expect("a buffer commit");
    s.settle(&mut client);
    assert!(
        s.chain().on_screen_scanned_out().is_empty(),
        "the window's new buffer is composited under the cover"
    );

    s.app
        .runtime
        .state_mut()
        .pick_abandoned(PickId::from_raw(1));
    drop(reply);
    let next = s.fullscreen_dmabuf(&mut client);
    client
        .attach_buffer(toplevel, next)
        .expect("a buffer commit");
    s.until(&mut client, "the buffer is scanned out again", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.end();
}

/// m6-plan 4.12 (appendix C's C-14, the decorations' half; R2): a decorated window's video
/// subsurface is scanned out on an overlay plane of the head while the window's decoration
/// (kokeWM's UI: the default stage's tree or the emergency frame, of one look) is composited
/// on the primary plane; a change of the decoration (the window loses the focus: the frame's
/// `#222222AA` becomes `#333333DD`, lighter) is drawn on the composited plane, and the
/// video's next buffers are scanned out on the overlay plane again.
#[test]
fn direct_scanout_returns_after_a_decorations_damage() {
    use crate::app::policy::bridge::Effect;
    use crate::testkit::client::{DecorationMode, ShmContents};
    use crate::vk_smithay::testing::read_image;
    use crate::wm::ops::WmOp;
    let env =
        koke_gpu::testing::GpuTestEnv::new("direct_scanout_returns_after_a_decorations_damage");
    let second = env.second_device();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.chain().set_planes(FakePlanes {
        primary: true,
        overlays: 1,
        cursor: false,
    });
    let mut client = s.connect();
    let toplevel = client.create_toplevel_without_commit().expect("a toplevel");
    client
        .decorate(toplevel, Some(DecorationMode::Server))
        .expect("a decoration");
    client.commit(toplevel).expect("the initial commit");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(
            toplevel,
            ShmContents::White {
                width: 160,
                height: 120,
            },
        )
        .expect("the window's buffer");
    s.until(&mut client, "the window is mapped", |s, _| {
        s.app.runtime.state().windows().iter().count() == 1
    });
    let (id, _) = s
        .app
        .runtime
        .state()
        .windows()
        .iter()
        .next()
        .expect("the window");
    s.until(&mut client, "kokeWM's UI decorates it, laid out", |s, _| {
        s.app.runtime.state().decoration_is_ui(id)
    });
    let frame = s.app.runtime.state().windows().rect(id).expect("placed");
    let video = client
        .create_subsurface(toplevel, (16, 40))
        .expect("a subsurface");
    client.commit(toplevel).expect("the parent's commit");
    s.play(&mut client, video);
    s.until(&mut client, "the video is on an overlay plane", |s, _| {
        !s.chain().on_screen_scanned_out().is_empty()
    });
    s.settle(&mut client);
    // The frame's left side, beside the window (4.5: 3 px wide), in output pixels (scale 1).
    let side = (frame.left() as u32 + 1, frame.top() as u32 + 60);
    let band = |s: &mut Session| {
        let buffer = s.chain().on_screen().expect("a composited frame");
        read_image(&second, &buffer).rgba(side.0, side.1)[0]
    };
    let focused = band(&mut s);

    let state = s.app.runtime.state_mut();
    let before = state.windows().focus();
    assert_eq!(before, Some(id), "the premise: the window is focused");
    state.apply_effect(Effect::Wm(WmOp::Focus(None)));
    state.tell_focus_change(before);
    s.until(&mut client, "the unfocused frame is drawn", |s, _| {
        !s.flip_pending() && band(s) > focused
    });
    s.play(&mut client, video);
    s.until(
        &mut client,
        "the video is on its overlay plane again",
        |s, _| !s.chain().on_screen_scanned_out().is_empty(),
    );
    s.settle(&mut client);
    assert!(
        !s.chain().on_screen_scanned_out().is_empty(),
        "it stays there once the decoration rests"
    );
    s.end();
    env.finish();
}

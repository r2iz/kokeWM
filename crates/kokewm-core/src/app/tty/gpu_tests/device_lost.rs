// SPDX-License-Identifier: GPL-3.0-or-later
//! The device-loss recovery of the TTY mode on the real GPU, with the fake KMS device, VT
//! and scanout (ADR-021; z2-rebuild plan B11–B15, B17): a loss at a submission (the real
//! detection path, `inject_loss_at_submission`) or injected as `kokectl debug gpu-lost` does
//! (`inject_gpu_lost`) is rebuilt in the process and the session goes on with one device; a
//! rebuild that fails, flips nothing in time or comes too often ends the session with exit
//! code 1; a loss the driver reports is rebuilt only with the kernel's proof, by default
//! (J-12539), and ends the session when `--debug-exit-on-real-loss` asks for that.
//!
//! A texture Smithay keeps for a surface is a weak handle (z2-rebuild plan 4.2), so it holds
//! no device; B12 draws a window and a layer surface through a hundred rebuilds and checks
//! that each keeps the entries of one renderer context (Smithay patch 8).

use std::os::fd::OwnedFd;
use std::time::Duration;

use koke_geom::Point;
use koke_gpu::testing::{
    GpuSlot, GpuTestEnv, SimulatedIdleWait, inject_loss_at_submission, replace_latest_fence,
    simulate_idle_wait,
};
use koke_gpu::{DeviceEpoch, SyncFile, census_keys};
use koke_ipc::{Request, Response, Value};
use koke_resource::retire::GpuPoint;
use koke_time::Clock as _;
use koke_timing::{ClockEvent, FrameClock as _};
use tracing::Level;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::heads::desk;
use super::{LIMITS, Session, config, one_line, parts_on};
use crate::app::census_keys::CLIENT_BUFFERS_IN_FLIGHT;
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::app::ipc::{IpcTarget as _, answer};
use crate::app::recovery::{RecoveryError, RecoveryLimits, RenderDeviceFactory};
use crate::app::selfcheck::ExitStatus;
use crate::app::tty::outputs::HeadFacts;
use crate::input::InputEvent;
use crate::output::configure::HeadId;
use crate::output::render_state::InvalidateReason;
use crate::testkit::client::{LayerSpec, ShmContents, TestClient};
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::log_capture::capture;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};
use crate::vk_smithay::VkRenderer;

mod color;

/// Limits no test reaches unless it means to: any number of losses, 10 s for the first flip.
const MANY_LOSSES: RecoveryLimits = RecoveryLimits {
    window: Duration::from_secs(60),
    losses: u32::MAX,
    first_flip: Duration::from_secs(10),
};
/// [`MANY_LOSSES`], with 200 ms for the first flip.
const QUICK_WATCHDOG: RecoveryLimits = RecoveryLimits {
    first_flip: Duration::from_millis(200),
    ..MANY_LOSSES
};
/// How many rebuilds B12 makes.
const REBUILDS: u64 = 100;
/// The height of B12's top panel.
const PANEL: u32 = 20;
/// What the static debug scene draws: an inverted rectangle (an effect, whose backdrop is
/// the scene's) and the HDR pattern's solids.
const STILL_SCENE: [&str; 3] = ["--debug-invert", "40,30,120,90", "--debug-hdr-pattern"];
/// [`STILL_SCENE`] with 40 ms of GPU work at the head of each composited frame: a readback
/// encoded in a frame's own submission rides behind it, so it is still on the GPU when that
/// loop iteration's look (`follow_color_pick`, from `flush_clients`) polls it unless the CPU
/// stalls longer than that in between.
const HELD_SCENE: [&str; 5] = [
    "--debug-invert",
    "40,30,120,90",
    "--debug-hdr-pattern",
    "--debug-gpu-delay",
    "40",
];
const DP2: HeadId = HeadId(521);
const DP4: HeadId = HeadId(535);

/// The TTY mode on `heads` with `args` and the recovery's `limits`, its first frames flipped
/// and the journal emptied.
fn lossy_on(args: &[&str], heads: Vec<HeadFacts>, limits: RecoveryLimits) -> Session {
    let mut cfg = config(args);
    cfg.recovery.limits = limits;
    let journal = TtyJournal::new();
    let (parts, validation) = parts_on(&cfg, LIMITS, &journal, DeviceState::new(), heads);
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");
    s.journal.take();
    s
}

/// [`lossy_on`] one head in the harness's mode.
fn lossy(args: &[&str], limits: RecoveryLimits) -> Session {
    lossy_on(args, vec![super::test_head(super::MODE)], limits)
}

/// A factory that cannot open a device.
struct NoDevice;

impl RenderDeviceFactory for NoDevice {
    type Renderer = VkRenderer;

    fn create(&mut self, _: DeviceEpoch, _: GpuPoint) -> Result<VkRenderer, RecoveryError> {
        Err(RecoveryError::Create("no device in this test".into()))
    }
}

impl Session {
    /// The devices alive (`gpu.devices`).
    fn devices(&self) -> u64 {
        self.app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(census_keys::DEVICES)
    }

    /// The compositor's own images alive (`gpu.image.compositor`): the cursor's images and
    /// its tiles.
    fn compositor_images(&self) -> u64 {
        self.app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(census_keys::IMAGE_COMPOSITOR)
    }

    /// The timestamp query pools alive (`gpu.query_pools`).
    fn query_pools(&self) -> u64 {
        self.app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(census_keys::QUERY_POOLS)
    }

    /// The generation of the device the session renders with.
    fn epoch(&mut self) -> DeviceEpoch {
        self.app.runtime.renderer_mut().gpu().epoch()
    }

    /// The next submission of the device fails as a lost device's does, and every head is
    /// drawn again in full, so that it submits.
    fn lose_at_next_submission(&mut self) {
        inject_loss_at_submission(self.app.runtime.renderer_mut().gpu(), 1);
        self.redraw_in_full();
    }

    /// `kokectl debug gpu-lost`.
    fn lose_by_ipc(&mut self) {
        self.app.inject_gpu_lost();
    }

    /// Every head is drawn again in full (as after a failed render).
    fn redraw_in_full(&mut self) {
        for head in self.app.heads.ids() {
            self.redraw_head_in_full(head);
        }
    }

    /// The loop takes what `client` sent and fires its due timers, without the ends of its
    /// iterations (nothing is drawn, no redraw request is acted on), until `done` holds.
    fn dispatch_until(
        &mut self,
        client: &mut TestClient,
        what: &str,
        mut done: impl FnMut(&mut Session) -> bool,
    ) {
        let start = MonotonicClock.now();
        loop {
            client.flush().expect("the client flushes");
            self.event_loop
                .dispatch(Some(super::DISPATCH), &mut self.app)
                .expect("the loop dispatches");
            if done(self) {
                return;
            }
            assert!(
                super::since(start) < super::MAX_WAIT,
                "{what}: not within {:?}",
                super::MAX_WAIT
            );
        }
    }

    /// `head`'s clock holds its frames, as a color switch holds its output, or releases
    /// them.
    fn hold_head(&mut self, head: HeadId, held: bool) {
        let now = self.app.runtime.now();
        let event = if held {
            ClockEvent::Hold
        } else {
            ClockEvent::Release
        };
        let h = self.app.heads.get_mut(head).expect("a head");
        let decision = h.clock.handle(event, now);
        self.app.apply(head, decision);
    }

    /// `head` is drawn again in full (as after a failed render).
    fn redraw_head_in_full(&mut self, head: HeadId) {
        let now = self.app.runtime.now();
        let h = self.app.heads.get_mut(head).expect("a head");
        h.output
            .invalidate_render_state(InvalidateReason::RenderError);
        let decision = h.clock.handle(ClockEvent::Damage, now);
        self.app.apply(head, decision);
    }

    /// Whether the `n`-th rebuild is done, or the session is stopping.
    fn rebuilt(&self, n: u64) -> bool {
        self.app.recovery.rebuilds() >= n || self.app.stop.is_stopping()
    }

    /// The session goes on.
    fn assert_going_on(&self) {
        assert!(
            !self.app.stop.is_stopping(),
            "the session ended: {:?}",
            self.app.stop.reason()
        );
    }

    /// Iterates until the `n`-th rebuild is done.
    fn until_rebuilt(&mut self, n: u64) {
        self.until_app("the device is rebuilt", |s| s.rebuilt(n));
        self.assert_going_on();
    }

    /// Whether a frame of the new device flipped on every head that shows one, and no flip
    /// is pending.
    fn new_frames_flipped(&mut self) -> bool {
        self.app.recovery.deadline().is_none()
            && self.app.heads.ids().into_iter().all(|head| {
                !self
                    .app
                    .heads
                    .get_mut(head)
                    .expect("a head")
                    .output
                    .presenter_mut()
                    .flip_pending()
            })
    }

    /// Iterates until a frame of the new device flipped on every head that shows one, and
    /// no flip is pending.
    fn until_new_frames_flipped(&mut self) {
        self.until_app("a frame of the new device flips", Self::new_frames_flipped);
    }

    /// A top panel of `client` (a layer surface that commits its one buffer), drawn and
    /// flipped.
    fn map_panel(&mut self, client: &mut TestClient) {
        let panel = client
            .create_layer_surface(&LayerSpec::top_panel(Layer::Top, PANEL))
            .expect("a layer surface");
        self.until(client, "the panel is configured", |_, c| {
            c.is_layer_configured(panel)
        });
        let queued = self.queued();
        client
            .ack_layer_and_attach(panel)
            .expect("the panel's buffer");
        self.until(client, "the panel's frame is queued", |s, _| {
            s.queued() > queued
        });
        self.settle(client);
    }

    /// The renderer contexts each window and layer surface keeps entries for in Smithay.
    fn contexts_per_surface(&self) -> Vec<usize> {
        self.app.runtime.state().renderer_contexts_per_surface()
    }

    /// Iterates until the session stops.
    fn until_stopped(&mut self) {
        self.until_app("the session stops", |s| s.app.stop.is_stopping());
    }

    /// The modesets the chains queued since the journal was last taken.
    fn modesets(&self) -> usize {
        self.journal
            .entries()
            .iter()
            .filter(|e| matches!(e, TtyEntry::Queue { modeset: true }))
            .count()
    }

    /// The fds of the sync files the census counts.
    fn sync_files(&self) -> u64 {
        self.app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(census_keys::FD_SYNC_FILE)
    }

    /// The client buffers the frames hold (`client_buffers_in_flight`).
    fn held(&self) -> u64 {
        self.app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(CLIENT_BUFFERS_IN_FLIGHT)
    }

    /// A client whose window's new buffer a frame in flight holds (with `--debug-gpu-delay`,
    /// the frame is still running).
    fn hold_a_window_buffer(&mut self) -> TestClient {
        let mut client = self.connect();
        let toplevel = self.map_window(&mut client);
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a buffer commit");
        self.until(&mut client, "a frame holds the window's buffer", |s, _| {
            s.held() > 0
        });
        client
    }
}

/// B11: a loss at a submission is seen through the failed present, the device is rebuilt
/// at the next iteration, a frame of the new device flips, and the session goes on with one
/// device and no validation message (the gate checks both generations).
#[test]
fn a_lost_device_is_rebuilt_and_the_session_goes_on() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    let before = s.app.runtime.last_submitted();

    let ((), log) = capture(|| {
        s.lose_at_next_submission();
        s.until_rebuilt(1);
        s.until_new_frames_flipped();
    });

    let lost = one_line(&log, "gpu lost");
    assert_eq!(lost.level, Level::WARN);
    assert_eq!(lost.field("cause"), Some("Detected"));
    let recovered = one_line(&log, "gpu recovered");
    assert_eq!(recovered.level, Level::INFO);
    assert_eq!(recovered.field("n"), Some("1"));
    assert_eq!(recovered.field("epoch"), Some("1"));
    assert_eq!(recovered.field("outcome"), Some("idle"));
    assert_eq!(recovered.field("devices"), Some("1"));
    assert_eq!(s.devices(), 1);
    assert_eq!(s.epoch(), DeviceEpoch::FIRST.next());
    assert!(s.app.runtime.last_submitted() > before);
    assert_eq!(s.modesets(), 0, "KMS is kept");
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.end();
}

/// Z3 (ADR-021: a new GPU holder resolves through the rebuild): the timestamp query pool
/// belongs to its device, so after a rebuild the census counts the new device's one pool
/// with one device (`gpu.devices` back to 1), and the new device's frames have their pass
/// times, the inverted rectangle's backdrop pass included.
#[test]
fn a_rebuild_leaves_no_query_pool_of_the_old_device() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    assert_eq!(s.query_pools(), 1);
    s.lose_at_next_submission();
    s.until_rebuilt(1);
    s.until_new_frames_flipped();
    assert_eq!(s.devices(), 1);
    assert_eq!(s.query_pools(), 1, "the old device's pool is gone");
    let point = s.app.runtime.last_submitted();
    match s.app.runtime.frame_times(point) {
        koke_render::FrameTimes::Measured(times) => {
            assert!(times.scene > Duration::ZERO, "{times:?}");
            assert!(times.backdrop > Duration::ZERO, "{times:?}");
        }
        other => panic!("the new device's frame: {other:?}"),
    }
    s.end();
}

/// C0 (ADR-021: a new GPU holder resolves through the rebuild): the cursor tile lives in its
/// output's scene, which the rebuild replaces, so the new device's frames composite the
/// cursor in a tile of their own. The compositor's images (the built-in arrow and its tile)
/// are as many after the rebuild as before, with one device and no validation message.
#[test]
fn a_rebuild_gives_the_cursor_a_tile_of_the_new_device() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    s.app
        .runtime
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&[])), 24);
    let output = s.head().id;
    let queued = s.queued();
    s.app.on_input(InputEvent::PointerMotionAbsolute {
        output,
        at: Point::new(100.0, 80.0),
        time_us: 1_000,
    });
    s.until_app("a frame with the cursor is on the screen", |s| {
        s.queued() > queued && !s.flip_pending()
    });
    let images = s.compositor_images();
    assert_eq!(images, 2, "the arrow's image and its tile");

    s.lose_at_next_submission();
    s.until_rebuilt(1);
    s.until_new_frames_flipped();

    assert_eq!(s.devices(), 1);
    assert_eq!(
        s.compositor_images(),
        images,
        "the new device's arrow and tile, and none of the old one's"
    );
    s.end();
}

/// B12 (R4, R5, R8a, R8b): a hundred rebuilds, half from a submission and half from
/// `kokectl debug gpu-lost`, with a window and a top panel (a layer surface that never
/// commits again) on the screen, each followed by a frame of the new device: one device,
/// each surface's textures and commit marks for one renderer context (the lost one's are
/// pruned at the re-import, Smithay patch 8), the census and the sync files as they were
/// after the first rebuild's frame, no modeset, the screen as it was before the first loss,
/// and no validation message. (The census before the first loss is no baseline: a renderer
/// imports each scanout buffer it draws to, and the window's and the panel's frames drew
/// to more of them than one frame of a new renderer does.)
#[test]
fn a_hundred_rebuilds_with_a_layer_surface_that_never_commits() {
    let env = GpuTestEnv::new("a_hundred_rebuilds_with_a_layer_surface_that_never_commits");
    let second = env.second_device();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    let mut client = s.connect();
    s.map_window(&mut client);
    s.map_panel(&mut client);
    let screen = |s: &mut Session| {
        let buffer = s.chain().on_screen().expect("a frame on the screen");
        crate::vk_smithay::testing::read_image(&second, &buffer)
    };
    let golden = screen(&mut s);
    assert_eq!(s.contexts_per_surface(), [1, 1]);
    let mut baseline = None;

    for n in 1..=REBUILDS {
        if n % 2 == 0 {
            s.lose_by_ipc();
        } else {
            s.lose_at_next_submission();
        }
        s.until(&mut client, "the device is rebuilt", |s, _| s.rebuilt(n));
        s.assert_going_on();
        s.until(&mut client, "a frame of the new device flips", |s, _| {
            s.new_frames_flipped()
        });
        assert_eq!(s.devices(), 1, "rebuild {n}");
        assert_eq!(
            s.contexts_per_surface(),
            [1, 1],
            "rebuild {n}: one renderer context per surface"
        );
        let ledger = (s.app.settled_census(), s.sync_files());
        let (census, sync_files) = baseline.get_or_insert_with(|| ledger.clone());
        let diff = census.diff(&ledger.0);
        assert!(diff.is_empty(), "rebuild {n}: the census differs:\n{diff}");
        assert_eq!(ledger.1, *sync_files, "rebuild {n}: the sync files");
    }

    assert_eq!(s.epoch().get(), REBUILDS);
    assert_eq!(s.modesets(), 0, "KMS is kept through every rebuild");
    assert!(
        screen(&mut s) == golden,
        "the screen differs from the one before the first loss"
    );
    drop(client);
    s.end();
    drop(second);
    env.finish();
}

/// B13: a flip queued before the loss stays pending through the rebuild and is not the new
/// device's first flip; once the new device's frame flipped, nothing waits on the lost
/// device: the timeline is past its last point, and the queued frame is the new device's.
#[test]
fn the_waits_of_the_lost_device_are_empty_within_one_frame() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    s.auto_flip = false;
    s.redraw_in_full();
    s.until_app("a frame is queued", |s| s.flip_pending());
    let old = s
        .head()
        .output
        .presenter_mut()
        .last_queued()
        .expect("a queued frame")
        .frame
        .gpu_work
        .expect("the GPU drew the frame");

    s.lose_by_ipc();
    s.until_rebuilt(1);
    assert!(s.flip_pending(), "the old flip is kept");
    s.flip();
    assert!(
        s.app.recovery.deadline().is_some(),
        "the old frame's flip is not the new device's"
    );
    s.until_app("the new device's frame is queued", |s| s.flip_pending());
    let new = s
        .head()
        .output
        .presenter_mut()
        .last_queued()
        .expect("a queued frame")
        .frame
        .gpu_work
        .expect("the GPU drew the frame");
    s.flip();

    assert!(new > old);
    assert!(s.app.recovery.deadline().is_none(), "the watchdog stopped");
    assert!(s.app.runtime.completed().expect("the new device") >= old);
    assert_eq!(
        s.app
            .runtime
            .state()
            .census()
            .snapshot()
            .count(CLIENT_BUFFERS_IN_FLIGHT),
        0
    );
    assert_eq!(
        s.journal.take().last(),
        Some(&TtyEntry::Flip),
        "the new device's frame flipped"
    );
    assert_eq!(s.modesets(), 0);
    s.end();
}

/// B14: a loss while the session is paused is rebuilt at once, and the resume draws as it
/// would have without the loss: no other modeset than the resume's own.
#[test]
fn a_loss_while_paused_rebuilds_and_the_resume_redraws() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, QUICK_WATCHDOG);

    s.pause();
    s.lose_by_ipc();
    s.until_rebuilt(1);
    s.run_for(Duration::from_millis(400));
    assert!(
        !s.app.stop.is_stopping(),
        "no flip can come while paused: {:?}",
        s.app.stop.reason()
    );
    let queued = s.queued();
    s.activate();
    s.until_app("the resume's frame is queued", |s| s.queued() > queued);
    s.until_new_frames_flipped();

    assert_eq!(
        s.journal.take(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
            TtyEntry::Flip,
        ]
    );
    assert_eq!(s.devices(), 1);
    s.end();
}

/// B14: a loss right after the resume, while the resume's frame is pending.
#[test]
fn a_loss_right_after_a_resume() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    s.pause();
    s.run_for(Duration::from_millis(20));

    s.activate();
    s.lose_by_ipc();
    s.until_rebuilt(1);
    s.until_new_frames_flipped();

    assert_eq!(s.devices(), 1);
    assert_eq!(s.modesets(), 1, "the resume's own modeset only");
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.end();
}

/// B14: a loss while a head's unplug settles: the head is let go, the others are rebuilt,
/// and none is set again.
#[test]
fn a_loss_while_a_hotplug_settles() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy_on(&STILL_SCENE, desk(), MANY_LOSSES);
    assert!(s.app.heads.get(DP4).is_some(), "DP-4 is driven");

    s.app.kms.set_connected(DP4.0, false);
    s.udev.connectors_changed();
    s.lose_by_ipc();
    s.until_rebuilt(1);
    s.until_app("DP-4 is let go", |s| s.app.heads.get(DP4).is_none());
    s.redraw_in_full();
    s.until_new_frames_flipped();

    assert_eq!(s.devices(), 1);
    assert_eq!(s.modesets(), 0, "no head is set again");
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.end();
}

/// B14: a loss during an apply of the desired outputs (kokectl's scale change, which makes
/// the output a new scene on the lost renderer): the change is carried out, and the rebuild
/// gives the output a scene of its new mode on the new device.
#[test]
fn a_loss_during_a_desired_outputs_apply() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy_on(&STILL_SCENE, desk(), MANY_LOSSES);

    s.lose_by_ipc();
    let done = answer(
        &mut s.app,
        Request::OutputScale {
            output: "DP-4".into(),
            scale: 2.0,
            save: false,
        },
    );
    s.until_rebuilt(1);
    s.until_new_frames_flipped();

    assert_eq!(done, Response::Ok(Value::Null));
    let id = s.app.heads.get(DP4).expect("DP-4").id;
    let (_, _, scale, ..) = s.layout(id);
    assert_eq!(scale, 2.0);
    assert_eq!(s.devices(), 1);
    assert_eq!(s.modesets(), 0, "a scale change touches no KMS state");
    s.end();
}

/// B14: a loss while DP-2 switches to HDR: the switch completes on the new device.
#[test]
fn a_loss_during_hdr_on() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy_on(&STILL_SCENE, desk(), MANY_LOSSES);

    let on = answer(
        &mut s.app,
        Request::OutputHdr {
            output: "DP-2".into(),
            on: true,
            sdr_white: None,
            peak: None,
            min: None,
            save: false,
        },
    );
    s.until_app("the switch holds DP-2", |s| {
        s.app.heads.get(DP2).is_some_and(|h| h.hdr.held())
    });
    s.lose_by_ipc();
    s.until_rebuilt(1);
    s.until_app("the switch is over", |s| {
        s.app.heads.get(DP2).is_some_and(|h| !h.hdr.held())
    });
    s.redraw_in_full();
    s.until_new_frames_flipped();

    assert_eq!(on, Response::Ok(Value::Null));
    let h = s.app.heads.get_mut(DP2).expect("DP-2");
    assert_eq!(
        h.output.presenter_mut().depth(),
        crate::output::drm::ScanoutDepth::Bits10,
        "DP-2 shows HDR"
    );
    assert_eq!(s.devices(), 1);
    s.end();
}

/// B15: a rebuild whose frames never flip (no vblank comes) is given up after the first
/// flip's limit: exit code 1.
#[test]
fn a_rebuild_without_a_flip_gives_up_with_exit_1() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, QUICK_WATCHDOG);
    s.auto_flip = false;

    let ((), log) = capture(|| {
        s.lose_by_ipc();
        s.until_rebuilt(1);
        s.until_stopped();
    });

    assert_eq!(one_line(&log, "gpu recovery gave up").level, Level::ERROR);
    let error = s
        .exit(false, ValidationMode::Fatal)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// B15: a factory that cannot open the next device gives up: exit code 1.
#[test]
fn a_failing_factory_gives_up_with_exit_1() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    s.app.devices = Box::new(NoDevice);

    let ((), log) = capture(|| {
        s.lose_by_ipc();
        s.until_stopped();
    });

    let failed = one_line(&log, "gpu recovery failed");
    assert_eq!(failed.level, Level::ERROR);
    assert!(
        failed
            .field("error")
            .is_some_and(|e| e.contains("cannot open the next GPU device")),
        "{failed:?}"
    );
    let error = s
        .exit(false, ValidationMode::Fatal)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// B15: the second head's new scene cannot be made: no head was given a new scene, the new
/// device is dropped at once, and the session ends with exit code 1 and clean exit checks.
#[test]
fn a_scene_failure_at_the_second_head_exits_1_with_clean_exit_checks() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy_on(&["--census-check"], desk(), MANY_LOSSES);
    s.app.rebuild_scene_fault = Some(1);

    let ((), log) = capture(|| {
        s.lose_by_ipc();
        s.until_stopped();
    });

    assert!(
        one_line(&log, "gpu recovery failed")
            .field("error")
            .is_some_and(|e| e.contains("cannot create the scene of output")),
        "{log:?}"
    );
    assert_eq!(s.devices(), 1, "the new device is gone");
    assert_eq!(s.epoch(), DeviceEpoch::FIRST, "the old renderer stays");
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(status.expect_err("the session failed").exit_code(), 1);
    let exit = one_line(&log, "exit");
    assert_eq!(
        exit.field("census"),
        Some("ok"),
        "{:?}",
        log.at_or_above(Level::ERROR)
    );
    assert_eq!(exit.field("validation_errors"), Some("0"));
    assert_eq!(exit.field("device"), Some("destroyed"));
}

/// B15: the third loss within the window gives up (`gpu lost too often`): exit code 1.
#[test]
fn the_third_loss_in_the_window_exits_1() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, RecoveryLimits::PRODUCTION);

    let ((), log) = capture(|| {
        for n in 1..=2 {
            s.lose_by_ipc();
            s.until_rebuilt(n);
            s.until_new_frames_flipped();
        }
        s.lose_by_ipc();
    });

    assert!(s.app.stop.is_stopping());
    assert_eq!(one_line(&log, "gpu lost too often").level, Level::ERROR);
    assert_eq!(log.lines("gpu recovered").len(), 2);
    let error = s
        .exit(false, ValidationMode::Fatal)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// B15: while the session is paused no flip can come, so the watchdog waits: a loss before
/// a long pause does not end the session, and the resume's frame stops the watchdog.
#[test]
fn a_loss_while_paused_does_not_trip_the_watchdog() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, QUICK_WATCHDOG);

    s.lose_by_ipc();
    s.until_rebuilt(1);
    s.pause();
    let paused = MonotonicClock.now();
    s.until_app("the pause outlasts the first flip's limit", |s| {
        MonotonicClock.now().saturating_duration_since(paused) > Duration::from_millis(600)
            || s.app.stop.is_stopping()
    });
    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.activate();
    s.until_new_frames_flipped();

    assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
    s.end();
}

/// B17: a loss the driver reported, whose latest submission the kernel finished, ends the
/// session with `--debug-exit-on-real-loss` (`RealLoss::Exit`), before any hold is dropped.
#[test]
fn a_driver_reported_loss_exits_1_when_exit_is_selected() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(
        &["--debug-gpu-delay", "40", "--debug-exit-on-real-loss"],
        MANY_LOSSES,
    );
    let client = s.hold_a_window_buffer();

    let ((), log) = capture(|| {
        simulate_idle_wait(
            s.app.runtime.renderer_mut().gpu(),
            SimulatedIdleWait::DeviceLost,
        );
        s.lose_by_ipc();
        s.iterate(None);
    });

    assert!(s.app.stop.is_stopping());
    assert!(
        one_line(&log, "gpu recovery failed")
            .field("error")
            .is_some_and(|e| e.contains("in-process rebuilds of real losses are off")),
        "{log:?}"
    );
    assert!(log.lines("gpu recovered").is_empty());
    assert!(
        s.held() > 0,
        "the frame's hold is not dropped by the recovery"
    );
    drop(client);
    let error = s
        .exit(false, ValidationMode::On)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// B17: under the default policy (`RealLoss::Rebuild` since 2026-12-10, J-12539), a loss the
/// driver reported and the kernel retired is rebuilt (`outcome=lost-retired`).
#[test]
fn a_driver_reported_loss_is_rebuilt_under_the_default_policy() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);

    let ((), log) = capture(|| {
        simulate_idle_wait(
            s.app.runtime.renderer_mut().gpu(),
            SimulatedIdleWait::DeviceLost,
        );
        s.lose_by_ipc();
        s.until_rebuilt(1);
        s.until_new_frames_flipped();
    });

    assert_eq!(
        one_line(&log, "gpu recovered").field("outcome"),
        Some("lost-retired")
    );
    assert_eq!(s.devices(), 1);
    s.end();
}

/// U1210#1: a loss injected at a submission refuses it before `vkQueueSubmit2`, so it is no
/// submission the driver failed (`GpuDevice::submit_failed`; the real one is koke-gpu's L0
/// `a_submission_the_driver_failed_with_the_loss_is_recorded`): seen at the failed present
/// and retired by the kernel, it is rebuilt under the default policy with
/// `submit_failed=false`.
#[test]
fn a_loss_injected_at_a_submission_is_no_failed_submission() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);

    let ((), log) = capture(|| {
        simulate_idle_wait(
            s.app.runtime.renderer_mut().gpu(),
            SimulatedIdleWait::DeviceLost,
        );
        s.lose_at_next_submission();
        s.until_rebuilt(1);
        s.until_new_frames_flipped();
    });

    let recovered = one_line(&log, "gpu recovered");
    assert_eq!(
        (
            recovered.field("cause"),
            recovered.field("outcome"),
            recovered.field("submit_failed")
        ),
        (Some("Detected"), Some("lost-retired"), Some("false"))
    );
    assert_eq!(s.devices(), 1);
    s.end();
}

/// B17: a loss the driver reported, whose latest submission the kernel did not finish in
/// time (its sync file is a pipe that never gets ready), ends the session even with
/// `--debug-rebuild-real-loss`, and releases nothing: the hold of a frame of the lost
/// device stays, so no client is told it may write a buffer that device might still read.
#[test]
fn an_unproven_driver_loss_exits_1_and_releases_nothing() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(
        &["--debug-gpu-delay", "40", "--debug-rebuild-real-loss"],
        MANY_LOSSES,
    );
    let client = s.hold_a_window_buffer();
    let (never, _writer): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");

    let ((), log) = capture(|| {
        let gpu = s.app.runtime.renderer_mut().gpu();
        simulate_idle_wait(gpu, SimulatedIdleWait::DeviceLost);
        replace_latest_fence(gpu, SyncFile::from_fd(never));
        s.lose_by_ipc();
        s.iterate(None);
    });

    assert!(s.app.stop.is_stopping());
    assert!(
        one_line(&log, "gpu recovery failed")
            .field("error")
            .is_some_and(|e| e.contains("did not confirm the end of its work")),
        "{log:?}"
    );
    assert_eq!(s.epoch(), DeviceEpoch::FIRST, "nothing was replaced");
    assert!(
        s.held() > 0,
        "the frame's hold is not dropped by the recovery"
    );
    drop(client);
    let error = s
        .exit(false, ValidationMode::On)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// B17: an idle wait that fails otherwise than with the loss gives up before anything is
/// dropped or created.
#[test]
fn a_failed_idle_wait_exits_1() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);

    let ((), log) = capture(|| {
        simulate_idle_wait(
            s.app.runtime.renderer_mut().gpu(),
            SimulatedIdleWait::OtherError,
        );
        s.lose_by_ipc();
        s.iterate(None);
    });

    assert!(
        one_line(&log, "gpu recovery failed")
            .field("error")
            .is_some_and(|e| e.contains("did not go idle")),
        "{log:?}"
    );
    assert_eq!(s.devices(), 1);
    let error = s
        .exit(false, ValidationMode::On)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// The status of a session that went on through a rebuild is a clean exit.
#[test]
fn a_session_rebuilt_once_exits_cleanly_with_the_census_check() {
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&["--census-check"], MANY_LOSSES);
    s.lose_by_ipc();
    s.until_rebuilt(1);
    s.until_new_frames_flipped();

    s.app.stop.stop(crate::app::stop::Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));

    assert_eq!(status.expect("a clean exit"), ExitStatus::Success);
    let exit = one_line(&log, "exit");
    assert_eq!(exit.field("gpu"), Some("idle"));
    assert_eq!(exit.field("census"), Some("ok"));
    assert_eq!(exit.field("device"), Some("destroyed"));
}

/// m6-plan 4.6 (X1; CP-M6-4, J-4655): a device loss in the TTY loop ends an open pick
/// through the rebuild itself (`Runtime::begin_rebuild`, whose `capture_device_lost` ends
/// it), answered as cancelled, and the input it owned is the clients' again (the pick's L2
/// calls `State::capture_device_lost` itself).
#[test]
fn a_rebuild_cancels_an_open_pick() {
    use koke_dbus::mutter::{PickError, PickId, PickKind, PickRequest};
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    let mut client = s.connect();
    s.map_window(&mut client);
    let (answer, reply) = koke_dbus::Reply::channel();
    s.app.runtime.state_mut().begin_pick(
        PickRequest {
            id: PickId::from_raw(1),
            kind: PickKind::Screenshot,
        },
        answer,
    );
    s.until(&mut client, "the pick is open", |s, _| {
        s.app.runtime.state().screenshot_owns_input()
    });

    s.lose_at_next_submission();
    s.until_rebuilt(1);
    assert!(
        !s.app.runtime.state().screenshot_owns_input(),
        "the rebuild ended the pick"
    );
    assert_eq!(
        reply.wait_blocking(Duration::ZERO),
        Ok(Err(PickError::Cancelled))
    );
    s.until_new_frames_flipped();
    s.end();
}

/// m6-plan 4.9 (X4; the wave 4b audit): a device loss while PickColor's magnifier is read
/// back (the pointer moving, a readback drawn on the device and not yet read) is rebuilt: the
/// rebuild lets go of the readback with the pick, so the lost device is dropped (no
/// `OldDeviceRetained`, no exit 1), and the pick is answered as cancelled. The GPU is held
/// ([`HELD_SCENE`]): a readback the GPU finished before the iteration's look is read there,
/// and the moved pointer asks the next one, so the look would never see one drawn. The wait
/// needs one look that sees it: each try moves the pointer and gives another readback.
#[test]
fn a_rebuild_while_the_magnifier_is_read_back_cancels_the_color_pick() {
    use koke_dbus::mutter::{PickError, PickId, PickKind, PickRequest};
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&HELD_SCENE, MANY_LOSSES);
    let mut client = s.connect();
    s.map_window(&mut client);
    let (answer, reply) = koke_dbus::Reply::channel();
    s.app.runtime.state_mut().begin_pick(
        PickRequest {
            id: PickId::from_raw(1),
            kind: PickKind::Color,
        },
        answer,
    );
    s.until(&mut client, "the pick is open", |s, _| {
        s.app.runtime.state().screenshot_owns_input()
    });
    let output = s.head().id;
    let mut x = 100.0;
    s.until(&mut client, "a magnifier's readback is drawn", |s, _| {
        if s.app.runtime.state().color_readback_drawn() {
            return true;
        }
        x += 1.0;
        s.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(x, 100.0),
            time_us: 1_000,
        });
        false
    });

    s.lose_by_ipc();
    s.until_rebuilt(1);
    assert!(
        !s.app.runtime.state().screenshot_owns_input(),
        "the rebuild ended the pick"
    );
    assert_eq!(
        reply.wait_blocking(Duration::ZERO),
        Ok(Err(PickError::Cancelled))
    );
    s.until_new_frames_flipped();
    s.end();
}

/// m8-plan 3.2's L3 (J-8437; written in M8's W-C C2, run after the user's answer to M7's Q38):
/// a live cursor of the policy's in the middle of its press's ripple when the device is lost
/// goes on on the new device: its CPU pictures are imported again there, the compositor's images
/// are as many as before the loss, one device, the session going on and no validation message.
/// H1-11 (W8): the new device's frames draw it: a capture with the cursor (an image copy of
/// the output) reads the ripple's fill around the hotspot after the rebuild; and the release
/// is drawn by a frame newer than the last one before it, flipped. W8-R3#13: that frame draws
/// the release's picture: once the press's motion ended (a quarter: 4 px of radius about the
/// hotspot) a capture reads no fill 12 px right of the hotspot, and after the release (whose
/// track jumps back to the whole: a track that ended keeps its end value, `koke_ui::animate`)
/// one reads it there and 12 px below. The ripple lies behind the arrow, whose tip is at the
/// hotspot (`CursorForm::Decorate`), so the fill is read where the arrow leaves it bare: left
/// of the hotspot, above it and beyond its slant.
#[test]
fn a_live_cursor_in_motion_goes_on_across_a_loss() {
    use koke_policy::contract::ui::{
        UiFill, UiLength, UiMotion, UiMotionValue, UiNode, UiNodeId, UiSegment, UiStyle, UiTrack,
        UiTrigger, UiVec2,
    };
    use koke_policy::contract::{
        CursorDecl, CursorForm, CursorId, CursorLive, CursorLook, CursorScope, Point as At,
    };

    use crate::app::cursor::declared::CursorDeclaration;
    use crate::testkit::input_codes::BTN_LEFT;

    let scale_track = |trigger, scale, duration_ms| UiTrack {
        trigger,
        segments: vec![UiSegment {
            delay_ms: 0,
            duration_ms,
            value: UiMotionValue::Scale(UiVec2 { x: scale, y: scale }),
            curve: None,
        }],
        repeat: None,
    };
    let _slot = GpuSlot::acquire();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    s.app
        .runtime
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&[])), 24);
    let ripple = UiNode {
        style: Some(UiStyle {
            width: Some(UiLength::Px(32.0)),
            height: Some(UiLength::Px(32.0)),
            fill: Some(UiFill::Solid(0x00C0_FFFF)),
            corner_radius: Some(16.0),
            ..UiStyle::default()
        }),
        // A rebuild takes a fraction of the press's time: the new device draws the rest of it.
        motion: Some(UiMotion {
            tracks: vec![
                scale_track(UiTrigger::Press, 0.25, 5000),
                scale_track(UiTrigger::Release, 1.0, 0),
            ],
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let (root, _) = koke_policy::ui::check::cursor_tree(ripple, true).expect("taken");
    let cursor = CursorDeclaration::of(
        CursorId(1),
        &CursorDecl {
            look: CursorLook::Tree(Box::new(root)),
            hotspot: At { x: 16.0, y: 16.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Decorate,
            brightness: 1.0,
            live: Some(CursorLive { buttons: 0 }),
        },
    )
    .expect("a look");
    s.app
        .runtime
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
    let output = s.head().id;
    let queued = s.queued();
    s.app.on_input(InputEvent::PointerMotionAbsolute {
        output,
        at: Point::new(100.0, 80.0),
        time_us: 1_000,
    });
    s.until_app("a frame with the cursor's picture is on the screen", |s| {
        s.queued() > queued && !s.flip_pending() && !s.app.runtime.state().output_animating(output)
    });
    let (width, _) = super::MODE;
    let width = usize::try_from(width).expect("a width");
    let fill_at = |shown: &[u8], (x, y): (usize, usize)| {
        let i = (y * width + x) * 4;
        let rgb = [shown[i + 2], shown[i + 1], shown[i]];
        let filled = rgb
            .iter()
            .zip([0x00_u8, 0xC0, 0xFF])
            .all(|(&shown, want)| shown.abs_diff(want) <= 2);
        (filled, rgb)
    };
    let (filled, tip) = fill_at(&cursor_capture(&mut s), (100, 80));
    assert!(!filled, "the arrow's tip over the ripple: {tip:02x?}");
    let images = s.compositor_images();
    s.app.on_input(InputEvent::PointerButton {
        button: BTN_LEFT,
        pressed: true,
        time_us: 2_000,
    });
    let queued = s.queued();
    s.until_app("the ripple's frames flip", |s| s.queued() > queued + 2);

    s.lose_at_next_submission();
    s.until_rebuilt(1);
    s.until_new_frames_flipped();
    let queued = s.queued();
    s.until_app("the ripple goes on on the new device", |s| {
        s.queued() > queued + 2
    });
    assert_eq!(s.devices(), 1);
    let shown = cursor_capture(&mut s);
    for at in [(99, 79), (99, 81), (101, 79), (98, 80), (100, 78)] {
        let (filled, rgb) = fill_at(&shown, at);
        assert!(
            filled,
            "the ripple's fill at {at:?} on the new device's frame: {rgb:02x?}"
        );
    }
    let (_, rgb) = fill_at(&shown, (100, 80));
    assert!(
        rgb.iter().zip(tip).all(|(a, b)| a.abs_diff(b) <= 2),
        "the arrow's tip over the ripple as on the lost device: {rgb:02x?}, {tip:02x?} there"
    );
    s.until_app("the press's motion ends, the ripple at a quarter", |s| {
        !s.app.runtime.state().output_animating(output)
    });
    let pressed = cursor_capture(&mut s);
    let (filled, rgb) = fill_at(&pressed, (99, 79));
    assert!(filled, "the quarter ripple about the hotspot: {rgb:02x?}");
    let (filled, rgb) = fill_at(&pressed, (112, 80));
    assert!(!filled, "no fill 12 px right of the hotspot: {rgb:02x?}");
    let before = s
        .head()
        .output
        .presenter_mut()
        .last_queued()
        .expect("a frame")
        .frame
        .id;
    s.app.on_input(InputEvent::PointerButton {
        button: BTN_LEFT,
        pressed: false,
        time_us: 3_000,
    });
    s.until_app("a frame of the release flips", |s| {
        !s.flip_pending()
            && !s.app.runtime.state().output_animating(output)
            && s.head()
                .output
                .presenter_mut()
                .last_queued()
                .is_some_and(|last| last.frame.id > before)
    });
    let released = cursor_capture(&mut s);
    for at in [(99, 79), (112, 80), (99, 92)] {
        let (filled, rgb) = fill_at(&released, at);
        assert!(
            filled,
            "the rest picture's fill at {at:?} after the release: {rgb:02x?}"
        );
    }
    assert_eq!(
        s.compositor_images(),
        images,
        "the new device's cursor images and tile, none of the old one's"
    );
    s.end();
}

/// ADR-028 decision 8: a cursor of the policy's on the cursor plane needs nothing of the
/// device: the first frame of the new one composites it as it does everything (decision 2),
/// the next one shows it on the plane again and leaves nothing of it below, and its next
/// picture is there with no work for the GPU.
#[test]
fn a_replacing_cursor_on_the_plane_stays_across_a_loss() {
    use koke_policy::contract::ui::{UiFill, UiLength, UiNode, UiNodeId, UiStyle};
    use koke_policy::contract::{
        CursorDecl, CursorForm, CursorId, CursorLive, CursorLook, CursorScope, Point as At,
    };

    use crate::app::cursor::declared::CursorDeclaration;
    use crate::testkit::fake_scanout::FakePlanes;
    use crate::testkit::input_codes::BTN_LEFT;

    let env = GpuTestEnv::new("a_replacing_cursor_on_the_plane_stays_across_a_loss");
    let second = env.second_device();
    let mut s = lossy(&STILL_SCENE, MANY_LOSSES);
    s.app
        .runtime
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&[])), 24);
    s.chain().set_planes(FakePlanes {
        cursor: true,
        ..FakePlanes::default()
    });
    s.chain().copy_cursor_like_smithay((64, 64).into());
    // What the primary plane shows at a place.
    let below = |s: &mut Session, x: u32| {
        let buffer = s.chain().on_screen().expect("a frame on the screen");
        let [r, g, b, _] = crate::vk_smithay::testing::read_image(&second, &buffer).rgba(x, 80);
        [r, g, b]
    };
    let square = UiNode {
        style: Some(UiStyle {
            fill: Some(UiFill::Solid(0x00C0_FFFF)),
            width: Some(UiLength::Px(32.0)),
            height: Some(UiLength::Px(32.0)),
            ..UiStyle::default()
        }),
        pressed: Some(UiStyle {
            fill: Some(UiFill::Solid(0xFFC0_00FF)),
            ..UiStyle::default()
        }),
        ..UiNode::new(UiNodeId(1))
    };
    let (root, _) = koke_policy::ui::check::cursor_tree(square, true).expect("taken");
    let cursor = CursorDeclaration::of(
        CursorId(1),
        &CursorDecl {
            look: CursorLook::Tree(Box::new(root)),
            hotspot: At { x: 16.0, y: 16.0 },
            scope: CursorScope::Everywhere,
            form: CursorForm::Replace,
            brightness: 1.0,
            live: Some(CursorLive { buttons: 0 }),
        },
    )
    .expect("a look");
    s.app
        .runtime
        .state_mut()
        .declare_policy_cursor(cursor)
        .expect("declared");
    let output = s.head().id;
    let shown_at = |x: i32| {
        Some(smithay::utils::Rectangle::new(
            (x - 16, 64).into(),
            (32, 32).into(),
        ))
    };
    let mut time_us = 0;
    let mut show_at = |s: &mut Session, x: i32, what: &str| {
        time_us += 1_000;
        s.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(f64::from(x), 80.0),
            time_us,
        });
        s.until_app(what, |s| {
            !s.flip_pending() && s.chain().on_screen_cursor() == shown_at(x)
        });
    };
    show_at(&mut s, 100, "the plane shows the picture");
    assert_eq!(s.compositor_images(), 0, "no texture, no tile");
    let bare = below(&mut s, 100);
    assert_ne!(bare, [0x00, 0xC0, 0xFF], "the scene's own");

    s.lose_at_next_submission();
    s.redraw_in_full();
    s.until_rebuilt(1);
    s.until_new_frames_flipped();
    assert_eq!(s.chain().on_screen_cursor(), None, "the first composites");
    assert_eq!(below(&mut s, 100), [0x00, 0xC0, 0xFF], "it is in the frame");
    show_at(&mut s, 104, "the plane shows it on");
    assert_eq!(below(&mut s, 100), bare, "and nothing of it is below");
    assert_eq!(s.devices(), 1);

    let at = |shown: &[u8], (x, y): (usize, usize)| {
        let width = usize::try_from(super::MODE.0).expect("a width");
        let i = (y * width + x) * 4;
        [shown[i + 2], shown[i + 1], shown[i]]
    };
    let composited = cursor_capture(&mut s);
    assert_eq!(at(&composited, (104, 80)), [0x00, 0xC0, 0xFF], "composited");
    show_at(&mut s, 100, "the plane shows it after the capture");
    let queued = s.queued();
    s.app.on_input(InputEvent::PointerButton {
        button: BTN_LEFT,
        pressed: true,
        time_us: 10_000,
    });
    s.until_app("the pressed picture flips", |s| {
        s.queued() > queued && !s.flip_pending() && !s.app.runtime.state().output_animating(output)
    });
    assert_eq!(s.chain().on_screen_cursor(), shown_at(100));
    let last = (s.head().output.presenter_mut().last_queued()).expect("a frame");
    assert_eq!(last.frame.gpu_work, None, "nothing for the GPU");
    let on_plane = s.chain().on_screen_cursor_pixels().expect("copied");
    let middle = &on_plane[(16 * 32 + 16) * 4..][..4];
    assert_eq!(middle, [0x00, 0xC0, 0xFF, 0xFF], "the pressed picture");
    let composited = cursor_capture(&mut s);
    assert_eq!(at(&composited, (100, 80)), [0xFF, 0xC0, 0x00], "pressed");
    s.end();
}

/// One frame of the head as an image copy of its output with the cursor (ext-image-copy-capture,
/// a client of its own): its pixels, ARGB8888 (B, G, R, A in memory) in the harness's mode.
fn cursor_capture(s: &mut Session) -> Vec<u8> {
    use crate::testkit::client::CaptureFrameState;

    let mut grim = s.connect();
    let output = s.head().name.clone();
    let session = grim.capture_output(&output, true).expect("a session");
    s.until(&mut grim, "the session is told its buffers", |_, c| {
        c.capture_constraints(session).is_some_and(|k| k.dones > 0)
    });
    let (width, height) = super::MODE;
    let frame = grim.capture_frame(session, width, height).expect("a frame");
    s.until(&mut grim, "the frame is ready", |_, c| {
        c.capture_frame_state(frame) == Some(CaptureFrameState::Ready)
    });
    let pixels = grim.capture_frame_pixels(frame).expect("its pixels");
    grim.destroy_capture_frame(frame);
    grim.destroy_capture(session);
    s.until(&mut grim, "the capture is gone", |s, _| {
        let id = s.head().id;
        s.app.runtime.state().capture_on_output(id) == crate::output::planes::Capture::None
    });
    pixels
}

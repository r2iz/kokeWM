// SPDX-License-Identifier: GPL-3.0-or-later
//! The TTY heads' rows of M5a's state-transition and failure-point tables (m5a-plan F2,
//! m5a-tables 5.3; the table is `testkit::state_tables`), through the real loop on the
//! fakes: what a head's planes hold through its events (a head let go, its turn-off refused
//! or impossible while its flip is pending,
//! a VT round trip, a refused queue, a flip event that comes after the abandon, an unproven
//! loss), the IPC's loss injection at its points and the census over twenty rebuilds
//! (5.3 (5)), the crossings of the lock, a color switch, DPMS and another head's hotplug
//! with the primary plane, an overlay plane and the cursor plane (5.3 (3)), two heads
//! deciding from one scene (5.3 (4)), and VRR through a mode change and a capture.
//!
//! A head scans a client buffer out on its primary plane (a fullscreen window's dmabuf) or
//! on an overlay plane (a fullscreen player's video subsurface): [`Plane`]. The holds are
//! read from the head, and a buffer the surface replaced is released only once nothing
//! holds it.

use std::os::fd::OwnedFd;
use std::time::Duration;

use koke_gpu::SyncFile;
use koke_gpu::testing::{GpuSlot, SimulatedIdleWait, replace_latest_fence, simulate_idle_wait};
use koke_geom::{GlobalLogical, Point, Rect};
use koke_time::Clock as _;
use smithay::backend::allocator::Fourcc;
use smithay::backend::renderer::element::Id;
use smithay::reexports::wayland_protocols::wp::presentation_time::server::wp_presentation_feedback::Kind;

use super::heads::small;
use super::vrr::vrr_mode;
use super::{LIMITS, MODE, Session, config, parts_on, since, test_head};
use crate::app::census_keys::SCANOUT_HOLDS;
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::app::content_rate::VIDEO_RATE;
use crate::app::control::{BackendControl as _, ConfigureMode};
use crate::app::ipc::IpcTarget as _;
use crate::app::nested::HostAllocator;
use crate::app::output_change::OutputChange;
use crate::app::policy::bridge::Effect;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::recovery::RecoveryLimits;
use crate::app::scanout_holds::HoldState;
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeSource};
use crate::input::InputEvent;
use crate::output::configure::{ColorOverrides, DesiredColor, HeadId, KmsStep, Mode, Power};
use crate::output::vrr::VrrMode;
use crate::output::{FrameId, NotTakenAt, PlaneFlags, RenderingFallback};
use crate::testkit::client::{
    ClientBuffer, ClientSubsurface, ClientToplevel, FeedbackEvent, ShmContents, TestClient,
};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::{CommitFailure, FakePlanes, FakeScanout, PlaneRefusal};
use crate::testkit::fake_sleep::FakeSleep;
use crate::testkit::fake_tty::{dp4_connector, mode_facts};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};
use crate::wm::ops::WmOp;

const DP2: HeadId = HeadId(dp2::CONNECTOR);
/// The slot count of Smithay's `Swapchain` (`SLOT_CAP`, not exported).
const SLOT_CAP: usize = 4;

/// Any number of losses, 10 s for the first flip of a rebuild.
const MANY_LOSSES: RecoveryLimits = RecoveryLimits {
    window: Duration::from_secs(60),
    losses: u32::MAX,
    first_flip: Duration::from_secs(10),
};

/// How long the machine sleeps in a suspend of the tests.
const SLEPT: Duration = Duration::from_secs(20);

/// How many rebuilds the census is watched over (m5a-tables 5.3 (5)).
const REBUILDS: u64 = 20;

/// The mode of the sessions' one head.
fn mode() -> Mode {
    Mode {
        size: koke_geom::Size::new(MODE.0, MODE.1).expect("a size"),
        refresh_mhz: 60_000,
    }
}

/// The frame of each hold (none is of a frame drawn and not queued).
fn frames(holds: &[HoldState]) -> Vec<FrameId> {
    holds
        .iter()
        .map(|state| match *state {
            HoldState::Preparing => panic!("a frame drawn and not queued: {holds:?}"),
            HoldState::Queued(id) | HoldState::OnScreen(id) | HoldState::Unknown(id) => id,
        })
        .collect()
}

/// The plane a test's client buffer is scanned out on.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Plane {
    /// A fullscreen window's dmabuf of the output's size, on the primary plane.
    Primary,
    /// A video subsurface's dmabufs (at a video's rate) of a fullscreen player whose own
    /// buffer has alpha, on an overlay plane over the composited window.
    Overlay,
}

/// The fake CRTC's planes for a buffer on `plane`, with a cursor plane or not.
fn planes(plane: Plane, cursor: bool) -> FakePlanes {
    FakePlanes {
        primary: true,
        overlays: usize::from(plane == Plane::Overlay),
        cursor,
    }
}

/// The size of the video's buffers.
const VIDEO: (i32, i32) = (64, 48);

/// A window of a client, and the buffer it shows on a plane: its own, or its video's.
struct Shown {
    client: TestClient,
    toplevel: ClientToplevel,
    video: Option<ClientSubsurface>,
    buffer: ClientBuffer,
}

impl Shown {
    /// The surface on the plane shows new buffers (a window, one of the output's size; a
    /// video, a second's worth of frames), the last of which becomes [`Shown::buffer`]; the
    /// one shown before is returned, no longer the surface's.
    fn replace(&mut self, s: &mut Session) -> ClientBuffer {
        let before = self.buffer;
        match self.video {
            None => {
                self.buffer = s.fullscreen_dmabuf(&mut self.client);
                self.client
                    .attach_buffer(self.toplevel, self.buffer)
                    .expect("a buffer commit");
            }
            Some(video) => {
                for _ in 0..VIDEO_RATE {
                    self.buffer = s.dmabuf(&mut self.client, Fourcc::Xrgb8888, VIDEO);
                    self.client
                        .attach_subsurface_buffer(video, self.buffer)
                        .expect("a video frame");
                }
            }
        }
        before
    }
}

impl Session {
    /// The TTY mode of one head with `args`, the recovery's `limits`, and a machine that
    /// sleeps when the test says so (`sleep`); its first frame flipped and the journal
    /// emptied.
    fn start_for_tables(args: &[&str], limits: RecoveryLimits, sleep: &FakeSleep) -> Self {
        let mut cfg = config(args);
        cfg.recovery.limits = limits;
        let journal = TtyJournal::new();
        let (mut parts, validation) = parts_on(
            &cfg,
            LIMITS,
            &journal,
            DeviceState::new(),
            vec![test_head(MODE)],
        );
        parts.sleep = Box::new(sleep.clone());
        let mut s = Self::from_parts(&cfg, parts, journal, validation);
        s.first_frame();
        s
    }

    /// A fullscreen window of a new client whose dmabuf the one head's primary plane scans
    /// out, flipped, with nothing left to draw.
    fn scanning_out(&mut self) -> Shown {
        self.scanning_out_on(Plane::Primary, false)
    }

    /// A new client's fullscreen window whose buffer the one head scans out on `plane`
    /// (with a cursor plane or not), flipped, with nothing left to draw.
    fn scanning_out_on(&mut self, plane: Plane, cursor: bool) -> Shown {
        self.chain().set_planes(planes(plane, cursor));
        let [head] = self.app.heads.ids()[..] else {
            panic!("one head");
        };
        self.fullscreen_on(head, plane)
    }

    /// A new client's window fullscreen on `head`, whose buffer `head`'s chain scans out on
    /// `plane` (the chain's planes as they are), flipped, with nothing left to draw.
    fn fullscreen_on(&mut self, head: HeadId, plane: Plane) -> Shown {
        let name = self.app.heads.get(head).expect("the head").name.clone();
        let mut client = self.connect();
        let toplevel = client.create_toplevel().expect("a toplevel");
        client
            .set_fullscreen_on(toplevel, &name)
            .expect("fullscreen");
        self.until(
            &mut client,
            "the toplevel is configured fullscreen",
            |_, c| c.last_configure(toplevel).is_some_and(|c| c.fullscreen),
        );
        let fourcc = match plane {
            Plane::Primary => Fourcc::Xrgb8888,
            Plane::Overlay => Fourcc::Argb8888,
        };
        let buffer = self.dmabuf(&mut client, fourcc, MODE);
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("the buffer commit");
        let mut shown = Shown {
            client,
            toplevel,
            video: None,
            buffer,
        };
        if plane == Plane::Overlay {
            let video = shown
                .client
                .create_subsurface(toplevel, (16, 16))
                .expect("a subsurface");
            shown.client.commit(toplevel).expect("the parent's commit");
            shown.video = Some(video);
            shown.replace(self);
        }
        self.until(&mut shown.client, "the buffer is scanned out", |s, _| {
            !s.chain_of(head).on_screen_scanned_out().is_empty()
        });
        self.settle_heads(&mut shown.client);
        shown
    }

    /// Iterates with `client` until no head has a flip pending or anything left to draw.
    fn settle_heads(&mut self, client: &mut TestClient) {
        self.until(client, "the outputs are idle", |s, _| {
            s.app
                .heads
                .iter_mut()
                .all(|(_, h)| !h.output.presenter_mut().flip_pending() && !h.clock.has_work())
        });
    }

    /// The client buffers the heads' planes hold (`app.scanout_holds`).
    fn scanout_holds(&self) -> u64 {
        self.census().count(SCANOUT_HOLDS)
    }

    /// The one hold of the one head, on screen: its frame.
    fn on_screen_hold(&mut self) -> FrameId {
        match self.holds()[..] {
            [HoldState::OnScreen(id)] => id,
            ref other => panic!("one hold on screen, not {other:?}"),
        }
    }

    /// Iterates with `client` for `d` at least.
    fn idle_with(&mut self, client: &mut TestClient, d: Duration) {
        let start = MonotonicClock.now();
        self.until(client, "time passes", |_, _| since(start) >= d);
    }

    /// `kokectl debug gpu-lost`, and iterates with `client` until the rebuild is done.
    fn lose_and_rebuild(&mut self, client: &mut TestClient) {
        let n = self.app.recovery.rebuilds();
        self.app.inject_gpu_lost();
        self.until(client, "the device is rebuilt", |s, _| {
            s.app.recovery.rebuilds() > n || s.app.stop.is_stopping()
        });
        assert!(
            !self.app.stop.is_stopping(),
            "the session ended: {:?}",
            self.app.stop.reason()
        );
    }

    /// With `auto_flip` off, the window shows a new buffer and its frame is queued, its
    /// flip pending.
    fn pend_a_scanout_flip(&mut self, shown: &mut Shown) {
        self.auto_flip = false;
        let queued = self.queued();
        shown.replace(self);
        self.until(
            &mut shown.client,
            "the new buffer's frame is queued",
            |s, _| s.queued() > queued,
        );
        assert!(self.flip_pending());
    }
}

/// m5a-tables 3.2 H-E9 on the TTY head: a head the configuration lets go turns its CRTC off
/// before its chain goes, and what its planes held retires at once (the buffer the window
/// replaced is released).
#[test]
fn a_head_let_go_retires_its_holds_with_its_turn_off() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out();
    assert_eq!(s.scanout_holds(), 1, "the premise: the buffer is held");

    s.app
        .configure_outputs(ConfigureMode::Apply, &[KmsStep::Disable(DP2)])
        .expect("the head let go");
    let first = shown.replace(&mut s);
    s.until(&mut shown.client, "the buffer is released", |_, c| {
        c.is_dmabuf_released(first)
    });

    assert_eq!(s.scanout_holds(), 0);
    assert!(s.journal.take().contains(&TtyEntry::TurnOff));
    s.end();
}

/// m5a-tables 3.2 H-E10 and H-E11 on the TTY head (cp-m5a-2-review B2-2): KMS refusing to
/// turn off the CRTC of a head the configuration lets go leaves what its planes showed held
/// (the buffer may still show), also once the window shows another buffer, until a
/// configuration whose commit sets that CRTC anew went through.
#[test]
fn a_head_let_go_whose_turn_off_kms_refuses_keeps_its_holds_until_a_configuration_sets_its_crtc() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out();
    s.chain().fail_next_turn_off(CommitFailure::Kms);

    s.app
        .configure_outputs(ConfigureMode::Apply, &[KmsStep::Disable(DP2)])
        .expect("the head let go");
    let first = shown.replace(&mut s);
    s.idle_with(&mut shown.client, Duration::from_millis(100));
    assert_eq!(s.scanout_holds(), 1, "H-E10: it may still show");
    assert!(!shown.client.is_dmabuf_released(first));

    s.app
        .configure_outputs(
            ConfigureMode::Apply,
            &[KmsStep::Enable {
                head: DP2,
                mode: mode(),
            }],
        )
        .expect("the head driven again");
    s.until(&mut shown.client, "the buffer is released", |_, c| {
        c.is_dmabuf_released(first)
    });
    s.end();
}

/// m5a-tables 3.2 H-E10 and H-E11 with a flip pending (cp-m5a-4-review G3-3): a
/// configuration runs while the head's flip is pending (`KmsOrder::configure_now` does not
/// wait for flips), and the head it lets go cannot turn its CRTC off then (the presenter
/// refuses while a flip is pending): what its planes held, the buffer on screen and the one
/// queued, stays held; the late event of that flip retires neither (the head is gone); a
/// configuration that sets the CRTC anew releases both.
#[test]
fn a_head_let_go_while_its_flip_is_pending_keeps_its_holds_until_a_configuration_sets_its_crtc() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out();
    let on_screen = shown.buffer;
    s.pend_a_scanout_flip(&mut shown);
    let queued = shown.buffer;
    let crtc = s.head().crtc;
    assert_eq!(s.scanout_holds(), 2, "the premise: on screen and queued");
    s.journal.take();

    s.app
        .configure_outputs(ConfigureMode::Apply, &[KmsStep::Disable(DP2)])
        .expect("the head let go while its flip is pending");
    assert!(
        !s.journal.take().contains(&TtyEntry::TurnOff),
        "no turn-off reaches the chain while the flip is pending"
    );
    assert_eq!(s.scanout_holds(), 2, "H-E10: both may still show");
    let now = s.monotonic_vblank_time();
    s.deliver_vblank_on(crtc, now);
    let replaced = shown.replace(&mut s);
    assert_eq!(replaced, queued);
    s.idle_with(&mut shown.client, Duration::from_millis(100));
    assert_eq!(
        s.scanout_holds(),
        2,
        "the late flip of the head let go retires nothing"
    );
    assert!(!shown.client.is_dmabuf_released(on_screen));
    assert!(!shown.client.is_dmabuf_released(queued));

    s.auto_flip = true;
    s.app
        .configure_outputs(
            ConfigureMode::Apply,
            &[KmsStep::Enable {
                head: DP2,
                mode: mode(),
            }],
        )
        .expect("the head driven again");
    s.until(&mut shown.client, "both buffers are released", |_, c| {
        c.is_dmabuf_released(on_screen) && c.is_dmabuf_released(queued)
    });
    s.end();
}

/// m5a-tables 3.2 H-E10 and H-E11 through a pause: a head let go while the session is away
/// cannot turn its CRTC off; its holds stay until the activation, which turns every CRTC
/// off.
#[test]
fn a_head_let_go_while_paused_keeps_its_holds_until_the_activation() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out();

    s.pause();
    s.iterate(Some(&mut shown.client));
    s.app
        .configure_outputs(ConfigureMode::Apply, &[KmsStep::Disable(DP2)])
        .expect("the head let go");
    let first = shown.replace(&mut s);
    s.idle_with(&mut shown.client, Duration::from_millis(100));
    assert_eq!(s.scanout_holds(), 1, "H-E10: no commit turned the CRTC off");
    assert!(!shown.client.is_dmabuf_released(first));

    s.activate();
    s.until(&mut shown.client, "the buffer is released", |_, c| {
        c.is_dmabuf_released(first)
    });
    s.end();
}

/// m5a-tables 3.2 H-E12 and H-E13, 5.3 (3) VT × primary and × overlay: a pause keeps what
/// the head scans out on `plane` (no commit took it off; its buffer stays held after the
/// surface replaced it), and the first flip after the activation retires it.
fn a_vt_round_trip_keeps_the_holds_until_the_first_flip_after_the_activation(plane: Plane) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out_on(plane, false);
    let before = s.on_screen_hold();

    s.pause();
    let first = shown.replace(&mut s);
    s.idle_with(&mut shown.client, Duration::from_millis(100));
    assert_eq!(s.holds(), [HoldState::OnScreen(before)], "H-E12");
    assert!(!shown.client.is_dmabuf_released(first));

    s.resume_until_flipped(&mut shown.client);
    s.until(&mut shown.client, "the buffer is released", |_, c| {
        c.is_dmabuf_released(first)
    });
    assert!(
        frames(&s.holds()).iter().all(|&id| id > before),
        "H-E13: {:?}",
        s.holds()
    );
    s.end();
}

#[test]
fn a_vt_round_trip_keeps_the_primary_planes_hold_until_the_first_flip_after_it() {
    a_vt_round_trip_keeps_the_holds_until_the_first_flip_after_the_activation(Plane::Primary);
}

#[test]
fn a_vt_round_trip_keeps_an_overlay_planes_hold_until_the_first_flip_after_it() {
    a_vt_round_trip_keeps_the_holds_until_the_first_flip_after_the_activation(Plane::Overlay);
}

/// m5a-tables 5.3 (2) the queue refused, on the TTY head: what it scans out stays held, the
/// refused frame holds nothing (H-E3), the commit's presentation feedback is not told the
/// refused frame, and the retry that queues and flips it presents it (`ZERO_COPY`) and
/// holds its buffer.
fn a_refused_queue_holds_nothing_of_its_frame(failure: CommitFailure) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out();
    let before = s.on_screen_hold();
    let feedback = shown
        .client
        .request_presentation_feedback(shown.toplevel)
        .expect("a feedback");
    s.chain().fail_next_queue(failure);
    s.journal.take();

    shown.replace(&mut s);
    s.until(&mut shown.client, "the refused commit", |s, _| {
        s.queue_attempts() > 0
    });
    assert_eq!(s.holds(), [HoldState::OnScreen(before)], "H-E3");
    assert!(shown.client.feedback_event(feedback).is_none());

    s.until(&mut shown.client, "the feedback is told", |_, c| {
        c.feedback_event(feedback).is_some()
    });
    match shown.client.feedback_event(feedback) {
        Some(FeedbackEvent::Presented(presented)) => {
            assert_ne!(presented.flags & Kind::ZeroCopy.bits(), 0, "{presented:?}");
        }
        other => panic!("not presented: {other:?}"),
    }
    s.settle(&mut shown.client);
    assert!(s.on_screen_hold() > before);
    s.end();
}

#[test]
fn a_queue_refused_with_eacces_holds_nothing_of_its_frame() {
    a_refused_queue_holds_nothing_of_its_frame(CommitFailure::NotMaster);
}

#[test]
fn a_queue_refused_with_ebusy_holds_nothing_of_its_frame() {
    a_refused_queue_holds_nothing_of_its_frame(CommitFailure::Kms);
}

#[test]
fn a_queue_refused_for_an_inactive_device_holds_nothing_of_its_frame() {
    a_refused_queue_holds_nothing_of_its_frame(CommitFailure::Inactive);
}

/// m5a-tables 5.3 (2) the flip's event late, and after `abandon_flip`, on the TTY head: a
/// flip pending across a suspend whose event does not come is abandoned after the wake (its
/// holds and the one before are unknown, H-E7); its event, stamped before the abandon and
/// coming after it, changes no hold (H-E6) and does not complete the frame the wake queued;
/// that frame's flip retires the unknown holds.
#[test]
fn a_flip_event_after_the_abandon_changes_no_hold_and_the_next_flip_retires_them() {
    let _slot = GpuSlot::acquire();
    let sleep = FakeSleep::default();
    let mut s = Session::start_for_tables(&[], RecoveryLimits::PRODUCTION, &sleep);
    let mut shown = s.scanning_out();
    let before = s.on_screen_hold();
    s.pend_a_scanout_flip(&mut shown);
    let pending = frames(&s.holds())[1];
    let before_the_abandon = s.monotonic_vblank_time();
    let queued = s.queued();

    sleep.sleep(SLEPT);
    s.iterate(Some(&mut shown.client));
    s.until(&mut shown.client, "the wake's frame is queued", |s, _| {
        s.queued() > queued
    });
    let unknown = vec![HoldState::Unknown(before), HoldState::Unknown(pending)];
    assert_eq!(s.holds()[..2], unknown, "H-E7");
    let holds = s.holds();
    s.wait_for_the_gpu();
    s.deliver_vblank(before_the_abandon);
    assert!(s.flip_pending(), "the late event is ignored");
    assert_eq!(s.holds(), holds, "H-E6");

    let now = s.monotonic_vblank_time();
    s.deliver_vblank(now);
    assert!(!s.flip_pending());
    assert!(
        frames(&s.holds()).iter().all(|&id| id > pending),
        "retired: {:?}",
        s.holds()
    );
    s.auto_flip = true;
    s.until(&mut shown.client, "the head is back", |s, _| {
        !s.app.suspend.is_waking()
    });
    s.end();
}

/// m5a-tables 3.2 H-E16 on the TTY head: a loss the kernel does not prove (the driver's,
/// whose latest submission never ends) ends the session, and lets go of no buffer the head
/// scans out until the exit.
#[test]
fn an_unproven_loss_lets_go_of_no_hold_until_the_exit() {
    let _slot = GpuSlot::acquire();
    let sleep = FakeSleep::default();
    let mut s = Session::start_for_tables(&["--debug-rebuild-real-loss"], MANY_LOSSES, &sleep);
    let mut shown = s.scanning_out();
    let before = s.on_screen_hold();
    let (never, _writer): (OwnedFd, OwnedFd) = rustix::pipe::pipe().expect("a pipe");

    let gpu = s.app.runtime.renderer_mut().gpu();
    simulate_idle_wait(gpu, SimulatedIdleWait::DeviceLost);
    replace_latest_fence(gpu, SyncFile::from_fd(never));
    s.app.inject_gpu_lost();
    s.iterate(Some(&mut shown.client));

    assert!(s.app.stop.is_stopping());
    assert_eq!(s.holds(), [HoldState::OnScreen(before)]);
    assert_eq!(s.scanout_holds(), 1);
    drop(shown);
    let error = s
        .exit(false, ValidationMode::On)
        .expect_err("the session failed");
    assert_eq!(error.exit_code(), 1);
}

/// m5a-tables 5.3 (5) after the queue, on the TTY head: a loss injected while a frame that
/// scans a buffer out waits for its flip keeps its hold queued (H-E15), and its flip, after
/// the rebuild, puts it on screen and retires the buffer before.
#[test]
fn a_loss_with_a_flip_pending_keeps_the_queued_hold_until_its_flip() {
    let _slot = GpuSlot::acquire();
    let sleep = FakeSleep::default();
    let mut s = Session::start_for_tables(&[], MANY_LOSSES, &sleep);
    let mut shown = s.scanning_out();
    let before = s.on_screen_hold();
    s.pend_a_scanout_flip(&mut shown);
    let holds = s.holds();
    let pending = frames(&holds)[1];

    s.lose_and_rebuild(&mut shown.client);
    assert_eq!(s.holds(), holds, "H-E15");
    assert!(s.flip_pending());

    s.flip();
    assert_eq!(s.holds(), [HoldState::OnScreen(pending)]);
    assert!(pending > before);
    s.auto_flip = true;
    s.settle(&mut shown.client);
    s.end();
}

/// m5a-tables 5.3 (5) between presents and before the replacing frame, and 5.3 (3) rebuild ×
/// primary, on the TTY head: a loss injected while the head scans a buffer out holds nothing
/// drawn and not queued (the IPC comes between presents), keeps the buffer on screen held
/// (H-E15) until the flip of the frame that replaces it: the rebuild's first frame, drawn
/// in full by the GPU whatever the planes' wish. The frame after it scans out again (on the
/// primary plane, or an overlay plane: rebuild × overlay).
fn a_loss_keeps_what_the_head_scans_out_until_its_composited_first_frame_flips(plane: Plane) {
    let _slot = GpuSlot::acquire();
    let sleep = FakeSleep::default();
    let mut s = Session::start_for_tables(&[], MANY_LOSSES, &sleep);
    let mut shown = s.scanning_out_on(plane, false);
    let before = s.on_screen_hold();
    s.auto_flip = false;
    let queued = s.queued();
    s.journal.take();

    s.lose_and_rebuild(&mut shown.client);
    assert_eq!(s.holds(), [HoldState::OnScreen(before)], "H-E15");
    s.until(
        &mut shown.client,
        "the rebuild's first frame is queued",
        |s, _| s.queued() > queued,
    );
    assert_eq!(s.holds()[0], HoldState::OnScreen(before), "until its flip");
    let last = s
        .head()
        .output
        .presenter_mut()
        .last_queued()
        .expect("a frame");
    assert!(last.frame.gpu_work.is_some(), "the GPU draws it");
    assert_eq!(
        s.chain().drawn_flags().last(),
        Some(&PlaneFlags::COMPOSITE),
        "whatever the planes' wish"
    );
    assert!(s.journal.entries().contains(&TtyEntry::Draw { full: true }));
    s.flip();
    assert_eq!(s.holds(), [], "H-E5: the composited frame retired it");
    assert!(s.chain().on_screen_scanned_out().is_empty());

    s.auto_flip = true;
    shown.replace(&mut s);
    s.until(
        &mut shown.client,
        "the next buffer is scanned out",
        |s, _| !s.chain().on_screen_scanned_out().is_empty(),
    );
    s.settle(&mut shown.client);
    assert!(s.on_screen_hold() > before);
    let wish = s.chain().drawn_flags().last().copied();
    let allowed = |f: PlaneFlags| match plane {
        Plane::Primary => f.primary,
        Plane::Overlay => f.overlay,
    };
    assert!(
        wish.is_some_and(allowed),
        "the policy's wish again: {wish:?}"
    );
    s.end();
}

#[test]
fn a_loss_keeps_the_primary_planes_hold_until_the_rebuilds_composited_frame_flips() {
    a_loss_keeps_what_the_head_scans_out_until_its_composited_first_frame_flips(Plane::Primary);
}

#[test]
fn a_loss_keeps_an_overlay_planes_hold_until_the_rebuilds_composited_frame_flips() {
    a_loss_keeps_what_the_head_scans_out_until_its_composited_first_frame_flips(Plane::Overlay);
}

/// m5a-tables 5.3 (5) during a pause, on the TTY head: a loss while the session is paused
/// keeps what the head scans out held (H-E12, H-E15), and the first flip after the
/// activation retires it.
#[test]
fn a_loss_while_paused_keeps_the_holds_until_the_first_flip_after_the_activation() {
    let _slot = GpuSlot::acquire();
    let sleep = FakeSleep::default();
    let mut s = Session::start_for_tables(&[], MANY_LOSSES, &sleep);
    let mut shown = s.scanning_out();
    let before = s.on_screen_hold();

    s.pause();
    s.lose_and_rebuild(&mut shown.client);
    let first = shown.replace(&mut s);
    s.idle_with(&mut shown.client, Duration::from_millis(100));
    assert_eq!(s.holds(), [HoldState::OnScreen(before)]);
    assert!(!shown.client.is_dmabuf_released(first));

    s.resume_until_flipped(&mut shown.client);
    s.until(&mut shown.client, "the buffer is released", |_, c| {
        c.is_dmabuf_released(first)
    });
    assert!(frames(&s.holds()).iter().all(|&id| id > before));
    s.end();
}

/// m5a-tables 5.3 (5) during DPMS's turn-off, on the TTY head: a head powered off while a
/// flip is pending turns its CRTC off at that flip; a loss injected before it keeps the
/// holds as they were (the turn-off not done), and the turn-off retires every one (H-E8).
#[test]
fn a_loss_while_a_head_turns_off_keeps_its_holds_until_the_turn_off() {
    let _slot = GpuSlot::acquire();
    let sleep = FakeSleep::default();
    let mut s = Session::start_for_tables(&[], MANY_LOSSES, &sleep);
    let mut shown = s.scanning_out();
    s.pend_a_scanout_flip(&mut shown);
    s.app
        .set_power(DP2, Power::Off)
        .expect("powered off at the flip");
    let holds = s.holds();
    assert_eq!(holds.len(), 2, "on screen, and queued: {holds:?}");

    s.lose_and_rebuild(&mut shown.client);
    assert_eq!(s.holds(), holds, "the turn-off not done");
    assert!(s.flip_pending());

    s.journal.take();
    s.flip();
    assert!(s.journal.take().contains(&TtyEntry::TurnOff));
    assert_eq!(s.holds(), [], "H-E8");
    assert_eq!(s.scanout_holds(), 0);
    s.auto_flip = true;
    s.end();
}

/// m5a-tables 5.3 (5) the census: twenty rebuilds while the head scans the window's two
/// buffers out in turn leave the holds, the client buffers the frames hold, the GPU's
/// devices, its imported dmabufs and sync files, and the process's open fds (the chain's
/// buffers, the DRM and dmabuf fds) where the first rebuild left them.
#[test]
fn twenty_rebuilds_while_scanning_out_leave_the_census_and_the_fds_flat() {
    let _slot = GpuSlot::acquire();
    let sleep = FakeSleep::default();
    let mut s = Session::start_for_tables(&[], MANY_LOSSES, &sleep);
    let mut shown = s.scanning_out();
    let buffers = [shown.buffer, s.fullscreen_dmabuf(&mut shown.client)];
    let rebuild = |s: &mut Session, shown: &mut Shown, n: u64| {
        s.lose_and_rebuild(&mut shown.client);
        let next = buffers[usize::from(n % 2 == 1)];
        shown
            .client
            .attach_buffer(shown.toplevel, next)
            .expect("a buffer commit");
        s.until(
            &mut shown.client,
            "the buffer is scanned out again",
            |s, _| !s.chain().on_screen_scanned_out().is_empty() && !s.flip_pending(),
        );
        s.settle(&mut shown.client);
    };
    rebuild(&mut s, &mut shown, 1);
    let baseline = (s.census_of_the_planes(), open_fds());

    for n in 2..=REBUILDS {
        rebuild(&mut s, &mut shown, n);
    }

    assert_eq!(s.app.recovery.rebuilds(), REBUILDS);
    assert_eq!((s.census_of_the_planes(), open_fds()), baseline);
    s.end();
}

impl Session {
    /// What the census counts of the planes' buffers and the GPU's: the holds, the client
    /// buffers in flight, the devices, the imported dmabufs and the sync files.
    fn census_of_the_planes(&self) -> [u64; 5] {
        let census = self.census();
        [
            census.count(SCANOUT_HOLDS),
            census.count(crate::app::census_keys::CLIENT_BUFFERS_IN_FLIGHT),
            census.count(koke_gpu::census_keys::DEVICES),
            census.count(koke_gpu::census_keys::IMAGE_IMPORTED_DMABUF),
            census.count(koke_gpu::census_keys::FD_SYNC_FILE),
        ]
    }
}

/// The process's open file descriptors.
fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd")
        .expect("the process's fds")
        .count()
}

/// A cursor plane, and no other plane that takes client buffers.
const CURSOR: FakePlanes = FakePlanes {
    primary: false,
    overlays: 0,
    cursor: true,
};

impl Session {
    /// The pointer moves to `x` on the one head's output (the session's cursor follows it),
    /// and a frame drawn after it is on the screen.
    fn point_at(&mut self, client: &mut TestClient, x: f64) {
        let [head] = self.app.heads.ids()[..] else {
            panic!("one head");
        };
        self.point_on(head, client, x);
    }

    /// The pointer moves to `x` on `head`'s output, and a frame of `head` drawn after it is
    /// on the screen.
    fn point_on(&mut self, head: HeadId, client: &mut TestClient, x: f64) {
        let output = self.app.heads.get(head).expect("the head").id;
        let queued = self.chain_of(head).queued().len();
        self.app.on_input(InputEvent::PointerMotionAbsolute {
            output,
            at: Point::new(x, 100.0),
            time_us: 1_000,
        });
        self.until(
            client,
            "a frame with the cursor there is on the screen",
            |s, _| {
                let h = s.app.heads.get_mut(head).expect("the head");
                let presenter = h.output.presenter_mut();
                presenter.chain_mut().inner_mut().queued().len() > queued
                    && !presenter.flip_pending()
            },
        );
    }

    /// The session shows its built-in arrow (its cursor theme has none) at `x`.
    fn show_the_cursor(&mut self, client: &mut TestClient, x: f64) {
        self.app
            .runtime
            .state_mut()
            .use_cursor_images(Box::new(FakeCursorTheme::with(&[])), 24);
        self.point_at(client, x);
    }

    /// The cursor plane refuses the cursor twice in a row (KMS's TEST), which rests it: the
    /// frames after composite the cursor.
    fn rest_the_cursor_plane(&mut self, client: &mut TestClient) {
        for x in [60.0, 70.0] {
            self.chain()
                .refuse_next(PlaneRefusal::Cursor(NotTakenAt::Test));
            self.point_at(client, x);
        }
        self.point_at(client, 80.0);
        assert!(
            self.chain().on_screen_cursor().is_none(),
            "the premise: the plane rests"
        );
    }

    /// The elements the frame on the one head's screen scans out.
    fn scanned_out_elements(&mut self) -> Vec<Id> {
        self.chain()
            .on_screen_scanned_out()
            .into_iter()
            .map(|scanned| scanned.id)
            .collect()
    }

    /// Asks the one head for `color`, and iterates with `client` until the switch ended.
    fn switch_color(&mut self, client: &mut TestClient, color: DesiredColor) {
        self.app.set_color(DP2, color).expect("the switch starts");
        self.until(client, "the switch ends", |s, _| {
            let h = s.head();
            !h.hdr.held() && !h.output.presenter_mut().flip_pending()
        });
    }
}

/// m5a-tables 5.3 (3) VT × cursor: the cursor plane is offered the cursor again from the
/// first frame after the activation, even if two refusals before the pause rested it (KMS
/// drives the CRTC anew).
#[test]
fn the_cursor_plane_is_tried_again_from_the_first_frame_after_a_vt_round_trip() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    s.chain().set_planes(CURSOR);
    let mut client = s.connect();
    s.show_the_cursor(&mut client, 50.0);
    assert!(s.chain().on_screen_cursor().is_some(), "the premise");
    s.rest_the_cursor_plane(&mut client);

    s.pause();
    s.iterate(Some(&mut client));
    s.resume_until_flipped(&mut client);

    assert!(
        s.chain().on_screen_cursor().is_some(),
        "the activation's first frame"
    );
    s.end();
}

/// m5a-tables 5.3 (3) DPMS × primary, × overlay and × cursor: a head powered off lets go of
/// what it scanned out on `plane` (H-E8); powered on, the buffer is scanned out again and the
/// cursor plane, rested before, is offered the cursor from the first frame.
fn a_head_powered_on_scans_out_again_and_tries_the_cursor_plane_from_its_first_frame(plane: Plane) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out_on(plane, true);
    s.show_the_cursor(&mut shown.client, 50.0);
    assert!(s.chain().on_screen_cursor().is_some(), "the premise");
    s.rest_the_cursor_plane(&mut shown.client);

    s.app.set_power(DP2, Power::Off).expect("powered off");
    assert_eq!(s.holds(), [], "H-E8");
    shown.replace(&mut s);
    let queued = s.queued();
    s.app.set_power(DP2, Power::On).expect("powered on");
    s.until(
        &mut shown.client,
        "the power-on's frame is on the screen",
        |s, _| s.queued() > queued && !s.flip_pending(),
    );

    assert!(
        s.chain().on_screen_cursor().is_some(),
        "the power-on's first frame"
    );
    s.until(
        &mut shown.client,
        "the buffer is scanned out again",
        |s, _| !s.chain().on_screen_scanned_out().is_empty() && !s.flip_pending(),
    );
    s.settle(&mut shown.client);
    assert!(
        matches!(s.holds()[..], [HoldState::OnScreen(_)]),
        "held again"
    );
    s.end();
}

#[test]
fn a_head_powered_on_scans_out_on_the_primary_plane_again_and_tries_the_cursor_plane() {
    a_head_powered_on_scans_out_again_and_tries_the_cursor_plane_from_its_first_frame(
        Plane::Primary,
    );
}

#[test]
fn a_head_powered_on_scans_out_on_an_overlay_plane_again_and_tries_the_cursor_plane() {
    a_head_powered_on_scans_out_again_and_tries_the_cursor_plane_from_its_first_frame(
        Plane::Overlay,
    );
}

/// m5a-tables 5.3 (3) lock × primary, × overlay and × cursor: while the session is locked
/// the window and its video are no candidates and the lock surface is (its dmabuf scanned
/// out on the primary plane in place of what the window showed on `plane`, which its flip
/// retires), and the cursor (the theme's) stays on its plane; after the unlock the window's
/// buffer is scanned out again on `plane`.
fn the_lock_surface_is_scanned_out_in_place_of_the_window_and_the_cursor_stays_on_its_plane(
    plane: Plane,
) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out_on(plane, true);
    s.show_the_cursor(&mut shown.client, 50.0);
    let window = s.scanned_out_elements();
    assert_eq!(window.len(), 1, "the premise");

    let mut locker = s.connect();
    locker.lock_session().expect("a lock");
    let name = s.head().name.clone();
    let surface = locker.lock_surface(&name).expect("a lock surface");
    s.until(&mut locker, "the lock surface is configured", |_, c| {
        !c.lock_surface_sizes(surface).is_empty()
    });
    let buffer = s.fullscreen_dmabuf(&mut locker);
    locker
        .attach_lock_surface_buffer(surface, buffer)
        .expect("the lock surface's buffer");
    s.until(&mut locker, "the lock holds", |_, c| c.is_locked());
    s.until(&mut locker, "the lock surface is scanned out", |s, _| {
        let scanned = s.scanned_out_elements();
        scanned.len() == 1 && scanned != window && !s.flip_pending()
    });
    assert_eq!(s.holds().len(), 1, "what the window showed retired");
    s.point_at(&mut locker, 90.0);
    assert!(
        s.chain().on_screen_cursor().is_some(),
        "the theme's cursor on its plane"
    );

    locker.unlock_session().expect("the unlock");
    locker
        .destroy_lock_surface(surface)
        .expect("the lock surface destroyed");
    s.iterate(Some(&mut locker));
    shown.replace(&mut s);
    s.until(
        &mut shown.client,
        "the window is scanned out again",
        |s, _| s.scanned_out_elements() == window && !s.flip_pending(),
    );
    drop(locker);
    s.end();
}

#[test]
fn the_lock_surface_is_scanned_out_in_place_of_the_windows_primary_plane() {
    the_lock_surface_is_scanned_out_in_place_of_the_window_and_the_cursor_stays_on_its_plane(
        Plane::Primary,
    );
}

#[test]
fn the_lock_surface_is_scanned_out_in_place_of_the_windows_overlay_plane() {
    the_lock_surface_is_scanned_out_in_place_of_the_window_and_the_cursor_stays_on_its_plane(
        Plane::Overlay,
    );
}

/// m5a-tables 5.3 (3) color × primary, × overlay and × cursor: an HDR output composites
/// what it scanned out on `plane` (`Encode`) and the cursor (`HdrOutput`); back in SDR both
/// are on their planes again.
fn a_color_switch_composites_the_planes_and_sdr_brings_them_back(plane: Plane) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out_on(plane, true);
    s.show_the_cursor(&mut shown.client, 50.0);
    assert!(s.chain().on_screen_cursor().is_some(), "the premise");

    s.switch_color(
        &mut shown.client,
        DesiredColor::Hdr(ColorOverrides::default()),
    );
    shown.replace(&mut s);
    s.point_at(&mut shown.client, 60.0);
    s.settle(&mut shown.client);
    assert!(s.chain().on_screen_scanned_out().is_empty(), "Encode");
    assert_eq!(s.holds(), []);
    assert!(s.chain().on_screen_cursor().is_none(), "HdrOutput");

    s.switch_color(&mut shown.client, DesiredColor::Sdr);
    shown.replace(&mut s);
    s.point_at(&mut shown.client, 70.0);
    s.until(
        &mut shown.client,
        "the buffer is scanned out again",
        |s, _| !s.chain().on_screen_scanned_out().is_empty() && !s.flip_pending(),
    );
    assert!(s.chain().on_screen_cursor().is_some(), "back on its plane");
    s.end();
}

#[test]
fn a_color_switch_composites_the_primary_plane_and_the_cursor_and_sdr_brings_them_back() {
    a_color_switch_composites_the_planes_and_sdr_brings_them_back(Plane::Primary);
}

#[test]
fn a_color_switch_composites_an_overlay_plane_and_the_cursor_and_sdr_brings_them_back() {
    a_color_switch_composites_the_planes_and_sdr_brings_them_back(Plane::Overlay);
}

/// m5a-tables 5.3 (2) every overlay refused, on the TTY head: the video the overlay plane
/// refuses is composited by the same frame (the GPU draws it), the new path draws the next
/// frame in full (4.12), and that frame's flip retires the overlay's hold (H-E5); the frame
/// after puts the video back on its plane.
#[test]
fn a_video_every_overlay_refuses_is_composited_and_its_hold_retires_at_the_flip() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();
    let mut shown = s.scanning_out_on(Plane::Overlay, false);
    let before = s.on_screen_hold();
    s.auto_flip = false;
    s.chain()
        .refuse_next(PlaneRefusal::Overlay(RenderingFallback::ScanoutFailed));
    let queued = s.queued();
    s.journal.take();

    shown.replace(&mut s);
    s.until(&mut shown.client, "the refused frame is queued", |s, _| {
        s.queued() > queued
    });
    let last = s
        .head()
        .output
        .presenter_mut()
        .last_queued()
        .expect("a frame");
    assert!(last.frame.gpu_work.is_some(), "composited by the GPU");
    s.flip();
    assert_eq!(s.holds(), [], "H-E5");
    assert!(s.chain().on_screen_scanned_out().is_empty());

    s.auto_flip = true;
    s.journal.take();
    shown.replace(&mut s);
    s.until(
        &mut shown.client,
        "the video is on its plane again",
        |s, _| !s.chain().on_screen_scanned_out().is_empty() && !s.flip_pending(),
    );
    assert!(
        s.journal.entries().contains(&TtyEntry::Draw { full: true }),
        "the path changed: drawn in full"
    );
    assert!(s.on_screen_hold() > before);
    s.end();
}

/// The second head of the hotplug tests: DP-4, in the harness's mode, without an EDID.
fn dp4() -> HeadFacts {
    HeadFacts::read(small(dp4_connector(), 320, 240), None)
}

const DP4: HeadId = HeadId(535);

impl Session {
    /// The chain of `head`.
    pub(super) fn chain_of(&mut self, head: HeadId) -> &mut FakeScanout<HostAllocator> {
        self.app
            .heads
            .get_mut(head)
            .expect("the head")
            .output
            .presenter_mut()
            .chain_mut()
            .inner_mut()
    }

    /// The states of `head`'s holds.
    fn holds_of(&mut self, head: HeadId) -> Vec<HoldState> {
        self.app
            .heads
            .get_mut(head)
            .expect("the head")
            .planes
            .holds()
            .holds()
            .map(|(_, state, _)| state)
            .collect()
    }

    /// `head` is plugged in or unplugged, the device says so, and iterates with `client`
    /// until it is driven or not.
    fn plug_and_follow(&mut self, client: &mut TestClient, head: HeadId, connected: bool) {
        self.app.kms.set_connected(head.0, connected);
        self.udev.connectors_changed();
        self.until(client, "the head follows its connector", |s, _| {
            s.driven().contains_key(&head) == connected
        });
    }
}

impl Session {
    /// Redraws the scene, unchanged, until `head` queues no frame for it: a redraw onto a
    /// buffer of the chain that no frame drew yet draws it in full and shows it, whatever the
    /// scene's damage. From then on a redraw with nothing changed leaves the screen alone.
    fn draw_every_buffer(&mut self, client: &mut TestClient, head: HeadId) {
        for _ in 0..=SLOT_CAP {
            let queued = self.chain_of(head).queued().len();
            self.app.runtime.state_mut().redraw_scene();
            self.iterate(Some(client));
            self.settle_heads(client);
            if self.chain_of(head).queued().len() == queued {
                return;
            }
        }
        panic!("a redraw with nothing changed goes on drawing {head:?}");
    }
}

/// m5a-tables 5.3 (3) hotplug × primary, × overlay and × cursor: another head unplugged and
/// plugged in again changes nothing of what DP-2 scans out on `plane` (its holds, its
/// buffer on screen) nor of its cursor plane. (That head's own holds retire with its
/// turn-off, H-E9, or stay, H-E10: the tests of a head let go above, the same path.)
fn a_hotplug_of_another_head_changes_nothing_of_this_heads_planes(plane: Plane) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![test_head(MODE), dp4()]);
    s.until_no_flip_pending("the first frames are flipped");
    s.chain_of(DP2).set_planes(planes(plane, true));
    let mut shown = s.fullscreen_on(DP2, plane);
    s.app
        .runtime
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&[])), 24);
    s.point_on(DP2, &mut shown.client, 50.0);
    s.draw_every_buffer(&mut shown.client, DP2);
    let holds = s.holds_of(DP2);
    let scanned = s.chain_of(DP2).on_screen_scanned_out().len();
    let cursor = s.chain_of(DP2).on_screen_cursor();
    assert!(scanned == 1 && cursor.is_some(), "the premise");

    s.plug_and_follow(&mut shown.client, DP4, false);
    s.until_no_flip_pending("the frames are flipped");
    assert_eq!(s.holds_of(DP2), holds);
    assert_eq!(s.chain_of(DP2).on_screen_scanned_out().len(), scanned);
    assert_eq!(s.chain_of(DP2).on_screen_cursor(), cursor);

    s.plug_and_follow(&mut shown.client, DP4, true);
    s.until_no_flip_pending("the frames are flipped");
    assert_eq!(s.holds_of(DP2), holds);
    assert_eq!(s.chain_of(DP2).on_screen_cursor(), cursor);
    s.end();
}

#[test]
fn a_hotplug_of_another_head_changes_nothing_of_this_heads_primary_and_cursor_planes() {
    a_hotplug_of_another_head_changes_nothing_of_this_heads_planes(Plane::Primary);
}

#[test]
fn a_hotplug_of_another_head_changes_nothing_of_this_heads_overlay_and_cursor_planes() {
    a_hotplug_of_another_head_changes_nothing_of_this_heads_planes(Plane::Overlay);
}

impl Session {
    /// The left edge of `head`'s output in the layout.
    fn left_of(&self, head: HeadId) -> f64 {
        let id = self.app.heads.get(head).expect("the head").id;
        f64::from(self.layout(id).0)
    }

    /// A new client's window (not fullscreen) showing a dmabuf of `fourcc` and `size`,
    /// mapped and put with its top left corner at `at` (the only window of the session).
    fn placed_window(
        &mut self,
        fourcc: Fourcc,
        size: (i32, i32),
        at: Point<f64, GlobalLogical>,
    ) -> Shown {
        let mut client = self.connect();
        let toplevel = client.create_toplevel().expect("a toplevel");
        self.until(&mut client, "the toplevel is configured", |_, c| {
            c.is_configured(toplevel)
        });
        let buffer = self.dmabuf(&mut client, fourcc, size);
        client
            .ack_configure_and_attach_buffer(toplevel, buffer)
            .expect("the buffer commit");
        self.until(&mut client, "the window is mapped", |s, _| {
            !s.app.runtime.state().windows().world().windows.is_empty()
        });
        let state = self.app.runtime.state_mut();
        let window = state.windows().world().windows[0].clone();
        let placed = Rect::new(at, window.rect.size()).expect("a frame");
        state.apply_effect(Effect::Wm(WmOp::Place(window.id, placed)));
        self.settle_heads(&mut client);
        Shown {
            client,
            toplevel,
            video: None,
            buffer,
        }
    }

    /// Whether `head`'s frame queued last was drawn by the GPU.
    fn composited(&mut self, head: HeadId) -> bool {
        self.app
            .heads
            .get_mut(head)
            .expect("the head")
            .output
            .presenter_mut()
            .last_queued()
            .is_some_and(|q| q.frame.gpu_work.is_some())
    }
}

/// m5a-tables 5.3 (4) a window across outputs, on two TTY heads deciding from one scene: a
/// window across the seam (no fullscreen window) is a candidate on neither head; a window
/// fullscreen on DP-4 is DP-4's candidate only, scanned out there, while DP-2 still
/// composites the window across.
#[test]
fn a_window_across_two_heads_is_no_candidate_and_a_fullscreen_one_only_on_its_head() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![test_head(MODE), dp4()]);
    s.until_no_flip_pending("the first frames are flipped");
    for head in [DP2, DP4] {
        s.chain_of(head).set_planes(planes(Plane::Primary, false));
    }
    let seam = s.left_of(DP4);
    let mut across = s.placed_window(Fourcc::Xrgb8888, (128, 96), Point::new(seam - 64.0, 20.0));
    assert!(s.chain_of(DP2).on_screen_scanned_out().is_empty());
    assert!(s.chain_of(DP4).on_screen_scanned_out().is_empty());

    let mut shown = s.fullscreen_on(DP4, Plane::Primary);
    s.settle_heads(&mut across.client);

    assert_eq!(s.chain_of(DP4).on_screen_scanned_out().len(), 1);
    assert!(matches!(s.holds_of(DP4)[..], [HoldState::OnScreen(_)]));
    assert!(s.chain_of(DP2).on_screen_scanned_out().is_empty());
    assert_eq!(s.holds_of(DP2), []);
    s.settle_heads(&mut shown.client);
    s.end();
}

/// m5a-tables 5.3 (4) one buffer on several outputs (H02), on two TTY heads deciding from one
/// scene: a video across the seam is scanned out on DP-4's overlay plane, which holds it,
/// and composited by DP-2's GPU frame (DP-2 has no overlay plane), which holds nothing.
#[test]
fn a_video_across_two_heads_is_scanned_out_on_one_and_composited_on_the_other() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![test_head(MODE), dp4()]);
    s.until_no_flip_pending("the first frames are flipped");
    s.chain_of(DP2).set_planes(planes(Plane::Primary, false));
    s.chain_of(DP4).set_planes(planes(Plane::Overlay, false));
    let seam = s.left_of(DP4);
    let mut shown = s.placed_window(Fourcc::Argb8888, (128, 96), Point::new(seam - 64.0, 20.0));
    let video = shown
        .client
        .create_subsurface(shown.toplevel, (32, 24))
        .expect("a subsurface");
    shown
        .client
        .commit(shown.toplevel)
        .expect("the parent's commit");
    shown.video = Some(video);
    shown.replace(&mut s);
    s.until(
        &mut shown.client,
        "the video is on DP-4's overlay plane",
        |s, _| !s.chain_of(DP4).on_screen_scanned_out().is_empty(),
    );
    s.settle_heads(&mut shown.client);

    assert!(matches!(s.holds_of(DP4)[..], [HoldState::OnScreen(_)]));
    assert!(s.chain_of(DP2).on_screen_scanned_out().is_empty());
    assert!(s.composited(DP2), "DP-2's GPU draws it");
    assert_eq!(s.holds_of(DP2), []);
    s.end();
}

/// m5a-tables 4.4 V-E14 on the TTY head: a configuration's modeset (the head's new mode, a
/// new chain on the same CRTC) carries the VRR wanted of the head, and its flip makes it the
/// applied value.
#[test]
fn a_mode_change_carries_the_vrr_wanted_and_applies_it_at_its_flip() {
    let _slot = GpuSlot::acquire();
    let mut head = test_head(MODE).with_vrr_capable(Some(true));
    head.vrr_range = Ok(Some(VrrRange {
        min_hz: 48,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    }));
    head.connector
        .modes
        .push(mode_facts(320, 240, 75_000, false));
    let mut s = Session::start_heads(&[], LIMITS, vec![head]);
    s.first_frame();
    s.app
        .change_output(&vrr_mode(VrrMode::Always))
        .expect("VRR wanted");
    s.until_app("a flip applies VRR", |s| {
        s.head().output.presenter_mut().vrr().applied == Some(true) && !s.flip_pending()
    });

    let change = OutputChange {
        output: "DP-2".into(),
        settings: OutputSettings {
            mode: Some(ModeSpec {
                width: 320,
                height: 240,
                refresh_mhz: Some(75_000),
            }),
            ..OutputSettings::default()
        },
        save: false,
    };
    s.app.change_output(&change).expect("the mode changed");

    assert!(s.flip_pending(), "the new mode's modeset");
    assert_eq!(s.chain().queued_vrr(), [true], "carries the wish");
    s.until_app("the modeset is flipped", |s| !s.flip_pending());
    assert_eq!(s.head().output.presenter_mut().vrr().applied, Some(true));
    s.end();
}

/// m5a-tables 5.3 (3) capture × VRR: an image-copy session of the head's output bans no VRR:
/// the frames it rides on keep the applied value, and so do those after it.
#[test]
fn a_capture_of_the_output_leaves_its_vrr_applied() {
    let _slot = GpuSlot::acquire();
    let mut head = test_head(MODE).with_vrr_capable(Some(true));
    head.vrr_range = Ok(Some(VrrRange {
        min_hz: 48,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    }));
    let mut s = Session::start_heads(&[], LIMITS, vec![head]);
    s.first_frame();
    s.app
        .change_output(&vrr_mode(VrrMode::Always))
        .expect("VRR wanted");
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.until(&mut client, "a flip applies VRR", |s, _| {
        s.head().output.presenter_mut().vrr().applied == Some(true) && !s.flip_pending()
    });
    let changed = |s: &mut Session, client: &mut TestClient| {
        let queued = s.queued();
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a buffer commit");
        s.until(client, "the frame is flipped", |s, _| {
            s.queued() > queued && !s.flip_pending()
        });
        s.head().output.presenter_mut().vrr().applied
    };

    let mut grim = s.connect();
    let output = s.head().name.clone();
    let session = grim.capture_output(&output, false).expect("a session");
    s.until(&mut grim, "the session is told its buffers", |_, c| {
        c.capture_constraints(session).is_some_and(|k| k.dones > 0)
    });
    for _ in 0..3 {
        assert_eq!(changed(&mut s, &mut client), Some(true), "while captured");
    }
    grim.destroy_capture(session);
    s.iterate(Some(&mut grim));
    assert_eq!(changed(&mut s, &mut client), Some(true), "after it");
    s.end();
}

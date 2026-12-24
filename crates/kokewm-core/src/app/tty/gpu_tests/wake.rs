// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 O6 in the TTY loop (m2-plan 3.27): waking from a suspend, faked by the time slept
//! growing (`FakeSleep`), never by a suspend. Each head is driven again (its color written,
//! its CRTC's state read back, a full frame) and read back: a flip pending across the
//! suspend whose event comes late is taken, one whose event does not come is abandoned three
//! refreshes after the wake (the flip watchdog does not end the session, and a late event of
//! it is ignored), and a link left bad or a CRTC without a mode are driven again. A wake
//! while the session is paused leaves the heads to the activation. A program that has the
//! user's input gives it back (ADR-042). A hundred wakes leave the census at its baseline
//! (the resume test frame, `testkit::resume_cycles`).

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use koke_dbus::Reply;
use koke_dbus::mutter::{CaptureId, CaptureRequest, DeviceKinds};
use koke_geom::Point;
use koke_gpu::testing::GpuSlot;
use koke_time::Clock as _;
use koke_timing::FlipLimits;
use smithay::backend::drm::DrmEventTime;
use tracing::Level;

use super::{LIMITS, MODE, Session, config, one_line, parts_on, since, test_head};
use crate::app::clock::MonotonicClock;
use crate::app::wake::FLIP_REFRESHES;
use crate::backend::tty::color::ConnectorColorState;
use crate::backend::tty::color::writer::CommitMode;
use crate::input::InputEvent;
use crate::testkit::client::{ClientToplevel, ShmContents, TestClient};
use crate::testkit::ei_client::{EiClient, Received};
use crate::testkit::fake_color_kms::{FakeColorKms, dp2};
use crate::testkit::fake_sleep::FakeSleep;
use crate::testkit::log_capture::capture;
use crate::testkit::resume_cycles::{CYCLES, ResumeCycles};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

/// How long the machine sleeps in each suspend of the tests.
const SLEPT: Duration = Duration::from_secs(20);
/// The refresh of the fake head's mode (60 Hz).
const REFRESH: Duration = Duration::from_micros(16_666);
const SDR: ConnectorColorState = ConnectorColorState::SDR;
/// Flip limits a flip pending across the suspend would reach in the test.
const SHORT_LIMITS: FlipLimits = FlipLimits {
    late: Duration::from_millis(300),
    lost: Duration::from_millis(600),
};
/// What a head driven again after a wake does, in order: its color written, its CRTC's
/// state read back, and a full frame (a modeset or not).
fn driven_again(modeset: bool) -> [TtyEntry; 4] {
    [
        TtyEntry::ColorApply(SDR),
        TtyEntry::ChainResume,
        TtyEntry::Draw { full: true },
        TtyEntry::Queue { modeset },
    ]
}

impl Session {
    /// A session of one head with `limits`, whose machine sleeps when the test says so.
    pub(super) fn start_sleeping(limits: FlipLimits) -> (Self, FakeSleep) {
        let cfg = config(&[]);
        let journal = TtyJournal::new();
        let (mut parts, validation) = parts_on(
            &cfg,
            limits,
            &journal,
            DeviceState::new(),
            vec![test_head(MODE)],
        );
        let sleep = FakeSleep::default();
        parts.sleep = Box::new(sleep.clone());
        (Self::from_parts(&cfg, parts, journal, validation), sleep)
    }

    /// The first frame is flipped, and with it whatever was queued after it: the journal
    /// begins with the wake.
    fn first_frame_alone(&mut self) {
        self.first_frame();
        self.until_app("no flip is pending", |s| !s.flip_pending());
        self.journal.take();
    }

    /// The machine sleeps, and wakes: the next iteration (made here) sees it.
    pub(super) fn sleep_and_wake(&mut self, sleep: &FakeSleep, client: Option<&mut TestClient>) {
        sleep.sleep(SLEPT);
        self.iterate(client);
    }

    /// Whether a head is on its way back from a suspend.
    pub(super) fn waking(&self) -> bool {
        self.app.suspend.is_waking()
    }

    /// Queues a frame of `toplevel` and leaves its flip pending (no more automatic flips),
    /// once the GPU has finished it. A flip still pending flips first: the read-back after
    /// a wake comes three refreshes after the full frame, which a loaded GPU may not have
    /// finished by then, and with no automatic flips no frame could be queued after it.
    pub(super) fn pend_a_flip(&mut self, client: &mut TestClient, toplevel: ClientToplevel) {
        assert!(self.auto_flip);
        self.until(client, "the flip before has flipped", |s, _| {
            !s.flip_pending()
        });
        self.auto_flip = false;
        let queued = self.queued();
        client
            .attach_shm(toplevel, ShmContents::Zero)
            .expect("a buffer commit");
        self.until(client, "a frame is queued", |s, _| s.queued() > queued);
        self.wait_for_the_gpu();
    }

    /// The color commits of the fake KMS that changed what it shows.
    pub(super) fn blocking_commits(color: &Rc<RefCell<FakeColorKms>>) -> usize {
        color
            .borrow()
            .commits()
            .iter()
            .filter(|(mode, _)| *mode == CommitMode::Blocking)
            .count()
    }
}

/// m2-plan 3.27: after a wake the head's color is written again, its CRTC's state read back
/// and a full frame drawn; a few refreshes later what KMS shows is read back, and the head
/// is back.
#[test]
fn a_wake_drives_the_head_again_in_full_and_reads_it_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame_alone();

    let ((), log) = capture(|| {
        s.sleep_and_wake(&sleep, None);
        assert!(s.waking(), "the wake is seen");
        s.until_app("the head is back", |s| !s.waking());
    });

    let journal = s.journal.take();
    assert_eq!(journal[..4], driven_again(false), "{journal:?}");
    let woke = one_line(&log, "woke from a suspend");
    assert_eq!(woke.level, Level::INFO);
    assert_eq!(woke.field("slept_ms"), Some("20000"));
    let back = one_line(&log, "the head is back from the suspend");
    assert_eq!(back.field("retries"), Some("0"));
    assert!(!s.app.stop.is_stopping());
    s.end();
}

/// m2-plan 3.27 (O6, a late flip): the event of the flip pending across the suspend comes
/// within the refreshes it is waited for: it is taken, nothing is abandoned, and the head
/// is driven again after it.
#[test]
fn a_flip_whose_event_comes_late_is_taken_and_not_abandoned() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.pend_a_flip(&mut client, toplevel);
    s.journal.take();

    s.sleep_and_wake(&sleep, Some(&mut client));
    assert!(s.waking() && s.flip_pending(), "the flip is waited for");
    assert!(s.journal.entries().is_empty(), "{:?}", s.journal.entries());
    let late = s.monotonic_vblank_time();
    s.deliver_vblank(late);
    s.auto_flip = true;
    s.until(&mut client, "the head is back", |s, _| !s.waking());

    let journal = s.journal.take();
    assert!(!journal.contains(&TtyEntry::AbandonFlip), "{journal:?}");
    assert_eq!(journal[0], TtyEntry::Flip);
    assert_eq!(journal[1..5], driven_again(false), "{journal:?}");
    s.end();
}

/// m2-plan 3.27 (O6, no flip; the watchdog does not end the session): the event of the
/// flip pending across the suspend does not come: the flip is abandoned three refreshes
/// after the wake, the head is driven again, and the session outlives the flip limits.
#[test]
fn a_flip_whose_event_never_comes_is_abandoned_and_the_watchdog_does_not_end_the_session() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(SHORT_LIMITS);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.pend_a_flip(&mut client, toplevel);
    s.journal.take();

    let woke = MonotonicClock.now();
    let ((), log) = capture(|| {
        s.sleep_and_wake(&sleep, Some(&mut client));
        s.until(&mut client, "the flip is abandoned", |s, _| {
            s.journal.entries().contains(&TtyEntry::AbandonFlip)
        });
    });
    assert!(
        since(woke) >= REFRESH * FLIP_REFRESHES,
        "abandoned {:?} after the wake",
        since(woke)
    );
    assert_eq!(
        one_line(
            &log,
            "the flip pending across the suspend did not complete; abandoning it"
        )
        .level,
        Level::WARN
    );
    s.auto_flip = true;
    let start = MonotonicClock.now();
    let ((), log) = capture(|| {
        s.until(&mut client, "the flip limits pass", |s, _| {
            !s.waking() && since(start) > SHORT_LIMITS.lost * 2
        });
    });

    assert!(!s.app.stop.is_stopping(), "the session goes on");
    assert!(log.lines("a flip did not complete within").is_empty());
    let journal = s.journal.take();
    assert_eq!(journal[0], TtyEntry::AbandonFlip);
    assert_eq!(journal[1..5], driven_again(false), "{journal:?}");
    s.end();
}

/// S6a (2026-10-07): the flip watchdog found the flip queued before each suspend late as the
/// machine woke (the monotonic time of the freeze before the suspend and of the resume
/// after it), before the iteration's end saw the wake. The way back sees to such a flip
/// (O6): the watchdog says so at INFO, not as a warning.
#[test]
fn a_flip_late_across_a_suspend_is_no_warning() {
    let _slot = GpuSlot::acquire();
    let limits = FlipLimits {
        late: Duration::from_secs(1),
        lost: Duration::from_secs(30),
    };
    let (mut s, sleep) = Session::start_sleeping(limits);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.pend_a_flip(&mut client, toplevel);
    std::thread::sleep(limits.late);

    sleep.sleep(SLEPT);
    let ((), log) = capture(|| {
        s.iterate(Some(&mut client));
        assert!(s.waking(), "the wake is seen");
        let late = s.monotonic_vblank_time();
        s.deliver_vblank(late);
        s.auto_flip = true;
        s.until(&mut client, "the head is back", |s, _| !s.waking());
    });

    assert_eq!(
        one_line(&log, "flip pending across a suspend for 1s").level,
        Level::INFO
    );
    assert_eq!(log.at_or_above(Level::WARN), Vec::<&_>::new());
    s.end();
}

/// The event of an abandoned flip that comes after all is told by its stamp (a vblank
/// before the flip was given up): it does not complete the frame queued since.
#[test]
fn the_late_event_of_an_abandoned_flip_does_not_complete_the_next_frame() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.pend_a_flip(&mut client, toplevel);
    let before_the_abandon = s.monotonic_vblank_time();
    let queued = s.queued();

    s.sleep_and_wake(&sleep, Some(&mut client));
    s.until(
        &mut client,
        "the frame of the drive again is queued",
        |s, _| s.queued() > queued,
    );
    s.wait_for_the_gpu();
    s.deliver_vblank(before_the_abandon);

    assert!(s.flip_pending(), "the late event is ignored");
    let now = s.monotonic_vblank_time();
    s.deliver_vblank(now);
    assert!(!s.flip_pending(), "a vblank after the abandon completes it");
    s.auto_flip = true;
    s.until(&mut client, "the head is back", |s, _| !s.waking());
    s.end();
}

/// The AMD machine (judgment-log 143.5): after the flip pending across the suspend was
/// abandoned, an event without a time cannot be told by its stamp, and is not taken for that
/// flip's late event: it completes the frame of the drive again (a commit that lit the CRTC
/// from planes without a framebuffer sends such an event at once).
#[test]
fn an_event_without_a_time_after_an_abandoned_flip_completes_the_next_frame() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.pend_a_flip(&mut client, toplevel);
    let queued = s.queued();

    s.sleep_and_wake(&sleep, Some(&mut client));
    s.until(
        &mut client,
        "the frame of the drive again is queued",
        |s, _| s.queued() > queued,
    );
    s.wait_for_the_gpu();
    s.deliver_vblank(DrmEventTime::Monotonic(Duration::ZERO));

    assert!(!s.flip_pending(), "the event without a time completes it");
    s.auto_flip = true;
    s.until(&mut client, "the head is back", |s, _| !s.waking());
    s.end();
}

/// m2-plan O6 (link-status BAD): the suspend left the link bad, and the first training
/// after it fails: the head is driven again after a delay, the next modeset trains the link,
/// and the head is back.
#[test]
fn a_link_left_bad_by_the_suspend_is_trained_again() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .keep_value(dp2::CONNECTOR, dp2::LINK_STATUS, 1);
    let commits = Session::blocking_commits(&color);

    let ((), log) = capture(|| {
        s.sleep_and_wake(&sleep, None);
        s.until_app("the link is trained", |_| {
            Session::blocking_commits(&color) > commits
        });
        // The link trains at the next modeset.
        color
            .borrow_mut()
            .stop_keeping(dp2::CONNECTOR, dp2::LINK_STATUS);
        s.until_app("the head is back", |s| !s.waking());
    });

    assert_eq!(Session::blocking_commits(&color), commits + 2);
    assert_eq!(
        color.borrow().value(dp2::CONNECTOR, dp2::LINK_STATUS),
        Some(0)
    );
    let retry = one_line(
        &log,
        "the head is not back from the suspend; driving it again",
    );
    assert_eq!(retry.level, Level::WARN);
    assert_eq!(retry.field("link_good"), Some("Some(false)"));
    let back = one_line(&log, "the head is back from the suspend");
    assert_eq!(back.field("retries"), Some("1"));
    let journal = s.journal.take();
    let count = |entry| journal.iter().filter(|&&e| e == entry).count();
    assert_eq!(count(TtyEntry::ColorApply(SDR)), 2, "{journal:?}");
    assert_eq!(count(TtyEntry::ChainResume), 2, "{journal:?}");
    assert!(!s.app.stop.is_stopping());
    s.end();
}

/// m2-plan O6 (0x0 retried): the suspend left the CRTC off, and the first reading after the
/// modeset that turns it on shows no mode yet: the head is driven again after a delay, and
/// read back with its mode.
#[test]
fn a_crtc_without_a_mode_after_the_suspend_is_driven_again() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame_alone();
    s.chain().turn_outputs_off();
    s.app.kms.show_no_mode(1);

    let ((), log) = capture(|| {
        s.sleep_and_wake(&sleep, None);
        s.until_app("the head is back", |s| !s.waking());
    });

    let journal = s.journal.take();
    assert_eq!(journal[..4], driven_again(true), "{journal:?}");
    assert_eq!(journal[4], TtyEntry::Flip);
    assert_eq!(journal[5..9], driven_again(false), "{journal:?}");
    let retry = one_line(
        &log,
        "the head is not back from the suspend; driving it again",
    );
    assert_eq!(retry.field("mode"), Some("None"));
    let back = one_line(&log, "the head is back from the suspend");
    assert_eq!(back.field("retries"), Some("1"));
    s.end();
}

/// A wake while the session is paused abandons the flip pending across the suspend (it is
/// no use of the device) and leaves the rest to the activation, which drives every head
/// again.
#[test]
fn a_wake_while_paused_leaves_the_heads_to_the_activation() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.pend_a_flip(&mut client, toplevel);
    s.pause();
    s.journal.take();

    s.sleep_and_wake(&sleep, Some(&mut client));
    s.until(&mut client, "the flip is abandoned", |s, _| {
        s.journal.entries().contains(&TtyEntry::AbandonFlip)
    });
    s.iterate(Some(&mut client));

    assert!(!s.waking());
    assert_eq!(s.journal.take(), [TtyEntry::AbandonFlip]);
    s.auto_flip = true;
    let queued = s.queued();
    s.activate();
    s.until(&mut client, "the resume's frame is flipped", |s, _| {
        s.queued() > queued && !s.flip_pending()
    });
    assert!(!s.app.stop.is_stopping());
    s.end();
}

/// m2-plan O6, O7: a hundred wakes, every other one with a flip abandoned, with a client's
/// window shown, leave the census at its baseline (compared as after a VT round trip); each
/// wake is timed until the head is read back as back.
#[test]
fn a_hundred_wakes_leave_the_census_at_its_baseline() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.sleep_and_wake(&sleep, Some(&mut client));
    s.until(&mut client, "the head is back", |s, _| !s.waking());
    s.settle(&mut client);
    let mut cycles = ResumeCycles::new("wakes", MonotonicClock, s.app.settled_census());

    for cycle in 0..CYCLES {
        s.journal.take();
        let abandons = cycle % 2 == 1;
        if abandons {
            s.pend_a_flip(&mut client, toplevel);
        }
        cycles.resume(|| {
            s.sleep_and_wake(&sleep, Some(&mut client));
            if abandons {
                s.until(&mut client, "the flip is abandoned", |s, _| {
                    s.journal.entries().contains(&TtyEntry::AbandonFlip)
                });
                s.auto_flip = true;
            }
            s.until(&mut client, "the head is back", |s, _| !s.waking());
        });
    }
    s.settle(&mut client);

    cycles.finish(&s.app.settled_census());
    assert!(!s.app.stop.is_stopping());
    s.journal.take();
    s.end();
}

/// ADR-042: a program that has the user's input gives it back at the wake, for a suspend
/// that logind did not tell of before it began.
#[test]
fn a_wake_gives_the_captured_input_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    let id = CaptureId::from_raw(1);
    let (answer, socket) = Reply::channel();
    let state = s.app.runtime.state_mut();
    state.input_capture(CaptureRequest::Open(id, DeviceKinds::ALL));
    state.input_capture(CaptureRequest::ConnectToEis(id, answer));
    // The loop watches a new connection when a D-Bus call made it, and this is none.
    let (connection, _) = state.take_ei_watches().remove(0);
    let mut program = EiClient::receiver(socket.wait_blocking(SLEPT).expect("a socket"));
    s.until_app("the program has the devices", |s| {
        program.pump();
        assert!(s.app.runtime.state_mut().dispatch_ei(connection));
        program.devices().len() == 2
    });
    let (answer, zones) = Reply::channel();
    let state = s.app.runtime.state_mut();
    state.input_capture(CaptureRequest::Zones(id, answer));
    let zones = zones.wait_blocking(SLEPT).expect("the zones");
    let (left, top) = (zones.zones[0].x, zones.zones[0].y);
    let bottom = top + i32::try_from(zones.zones[0].height).unwrap() - 1;
    let (answer, barrier) = Reply::channel();
    state.input_capture(CaptureRequest::AddBarrier {
        id,
        serial: zones.serial,
        line: (left, top, left, bottom),
        answer,
    });
    assert_eq!(barrier.wait_blocking(SLEPT).expect("an answer"), Ok(1));
    state.input_capture(CaptureRequest::Enable(id));
    s.app.on_input(InputEvent::PointerMotion {
        delta: Point::new(-10_000.0, 0.0),
        unaccel: Point::new(-10_000.0, 0.0),
        time_us: 1_000,
    });
    assert!(s.app.runtime.state().captures_input());

    s.sleep_and_wake(&sleep, None);
    assert!(s.waking(), "the wake is seen");
    assert!(!s.app.runtime.state().captures_input());
    s.until_app("the head is back", |s| !s.waking());
    program.pump();
    let (start, stop) = (Received::Start(1), Received::Stop);
    let received = program.take_received();
    assert_eq!(received, [start, start, stop, stop], "of both devices");
    let state = s.app.runtime.state_mut();
    state.input_capture(CaptureRequest::Close(id));
    s.end();
}

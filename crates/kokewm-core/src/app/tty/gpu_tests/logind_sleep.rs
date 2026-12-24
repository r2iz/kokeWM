// SPDX-License-Identifier: GPL-3.0-or-later
//! A sleep logind announces, in the TTY loop (ADR-024 decision 12): the machine waits until
//! the head's CRTC is off, after the flip pending then; after the wake the head is powered on
//! and read back as one that was on through the suspend is (`wake`), with the same tries
//! again. Should logind never tell of the wake, the time slept, a VT switch back and kokectl
//! each light the head. logind is played by the test, and the machine never sleeps
//! (`FakeSleep`).

use std::io::Read as _;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

use koke_dbus::logind::SleepDelay;
use koke_gpu::testing::GpuSlot;
use tracing::Level;

use super::{LIMITS, Session, one_line};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::log_capture::capture;
use crate::testkit::tty_journal::TtyEntry;

/// How a head powered on draws its first frame.
const POWERED_ON: [TtyEntry; 3] = [
    TtyEntry::ChainResume,
    TtyEntry::Draw { full: true },
    TtyEntry::Queue { modeset: true },
];

/// logind's end of a delay inhibitor.
struct Logind(UnixStream);

impl Logind {
    fn new() -> (Self, SleepDelay) {
        let (kept, given) = UnixStream::pair().expect("a pair");
        kept.set_nonblocking(true).expect("non-blocking");
        (Self(kept), SleepDelay::holding(OwnedFd::from(given)))
    }

    /// Whether the machine may sleep.
    fn is_let_go(&mut self) -> bool {
        matches!(self.0.read(&mut [0]), Ok(0))
    }
}

impl Session {
    /// The machine announces a sleep, and may sleep once the head is off.
    fn go_to_sleep(&mut self) {
        let (mut logind, delay) = Logind::new();
        self.app.runtime.state_mut().prepare_for_sleep(delay);
        self.until_app("the machine may sleep", |_| logind.is_let_go());
        assert_eq!(self.lit_and_powered(), (false, false));
        assert!(self.journal.take().contains(&TtyEntry::TurnOff));
    }

    /// Iterates until the head shows the frame that lights it.
    fn until_lit(&mut self) {
        self.until_app("the head is on", |s| {
            s.lit_and_powered() == (true, true)
                && !s.flip_pending()
                && s.journal.entries().contains(&TtyEntry::Flip)
        });
        let journal = self.journal.take();
        for step in POWERED_ON {
            assert!(journal.contains(&step), "{step:?}: {journal:?}");
        }
    }
}

/// The delay is held while the flip pending at the announcement is, and let go once the CRTC
/// is off. After the wake the head is powered on, not driven a second time, and read back.
#[test]
fn a_sleep_waits_for_the_crtc_and_the_head_is_read_back_after_it() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.pend_a_flip(&mut client, toplevel);
    s.journal.take();

    let (mut logind, delay) = Logind::new();
    s.app.runtime.state_mut().prepare_for_sleep(delay);
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    assert!(!logind.is_let_go(), "the flip is pending");
    assert!(s.journal.entries().is_empty(), "{:?}", s.journal.entries());
    let shown = s.monotonic_vblank_time();
    s.deliver_vblank(shown);
    s.until(&mut client, "the machine may sleep", |_, _| {
        logind.is_let_go()
    });
    assert_eq!(s.journal.take(), [TtyEntry::Flip, TtyEntry::TurnOff]);
    s.auto_flip = true;

    let ((), log) = capture(|| {
        s.app.runtime.state_mut().resumed_from_sleep();
        s.sleep_and_wake(&sleep, Some(&mut client));
        assert!(s.waking(), "the head is on its way back");
        s.until(&mut client, "the head is back", |s, _| !s.waking());
    });

    let journal = s.journal.take();
    assert_eq!(journal[..3], POWERED_ON, "{journal:?}");
    let drives = journal
        .iter()
        .filter(|&&entry| entry == TtyEntry::ChainResume)
        .count();
    assert_eq!(drives, 1, "{journal:?}");
    let back = one_line(&log, "the head is back from the suspend");
    assert_eq!(back.field("retries"), Some("0"));
    assert_eq!(s.lit_and_powered(), (true, true));
    s.end();
}

/// m2-plan O6 (link-status BAD) after a sleep logind announced: the head's power-on leaves
/// its link bad, which the read-back finds: the head is driven again until the link trains.
#[test]
fn a_link_left_bad_after_a_sleep_logind_announced_is_trained_again() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    s.go_to_sleep();
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .keep_value(dp2::CONNECTOR, dp2::LINK_STATUS, 1);

    let ((), log) = capture(|| {
        s.app.runtime.state_mut().resumed_from_sleep();
        s.sleep_and_wake(&sleep, None);
        s.until_lit();
        let commits = Session::blocking_commits(&color);
        s.until_app("the head is driven again", |_| {
            Session::blocking_commits(&color) > commits
        });
        // The link trains at the next modeset.
        color
            .borrow_mut()
            .stop_keeping(dp2::CONNECTOR, dp2::LINK_STATUS);
        s.until_app("the head is back", |s| !s.waking());
    });

    assert_eq!(
        color.borrow().value(dp2::CONNECTOR, dp2::LINK_STATUS),
        Some(0)
    );
    let retries = log.lines("the head is not back from the suspend; driving it again");
    assert!(!retries.is_empty());
    for retry in &retries {
        assert_eq!(retry.level, Level::WARN);
        assert_eq!(retry.field("link_good"), Some("Some(false)"));
    }
    let back = one_line(&log, "the head is back from the suspend");
    assert_eq!(
        back.field("retries"),
        Some(retries.len().to_string().as_str())
    );
    assert!(!s.app.stop.is_stopping());
    s.end();
}

/// logind never tells of the wake (it went away while the machine slept): the time slept
/// does, and the head is lit and read back all the same.
#[test]
fn the_time_slept_lights_the_head_without_logind() {
    let _slot = GpuSlot::acquire();
    let (mut s, sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();
    s.go_to_sleep();

    let ((), log) = capture(|| {
        s.sleep_and_wake(&sleep, None);
        s.until_lit();
        s.until_app("the head is back", |s| !s.waking());
    });

    one_line(&log, "the head is back from the suspend");
    s.end();
}

/// Neither logind nor the time slept tells of the wake: a VT switch back lights the head,
/// and `kokectl output * power on` does.
#[test]
fn a_vt_switch_back_and_kokectl_light_the_head_without_logind() {
    let _slot = GpuSlot::acquire();
    let (mut s, _sleep) = Session::start_sleeping(LIMITS);
    s.first_frame();

    s.go_to_sleep();
    s.pause();
    for _ in 0..3 {
        s.iterate(None);
    }
    assert_eq!(s.lit_and_powered(), (false, false));
    s.activate();
    s.until_lit();

    s.go_to_sleep();
    s.power_all(true);
    s.until_lit();
    s.end();
}

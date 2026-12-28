// SPDX-License-Identifier: GPL-3.0-or-later
//! A sleep logind announces, in the TTY loop (ADR-024 decision 12): the machine waits until
//! the head's CRTC is off, after the flip pending then; after the wake the head is powered on
//! and read back as one that was on through the suspend is (`wake`), with the same tries
//! again. Should logind never tell of the wake, the time slept, a VT switch back and kokectl
//! each light the head. A head made anew while the machine slept (its mode changed, it began
//! or ended to mirror, it was turned off and on, it went and came back, it was leased) is lit
//! after the wake as one that was not is. logind is played by the test, and the machine never
//! sleeps (`FakeSleep`).

use std::io::Read as _;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use koke_dbus::logind::SleepDelay;
use koke_gpu::testing::GpuSlot;
use koke_ipc::{Request, Response, Value};
use tracing::Level;

use super::output_change::{DESK, DP2, DP4, mode, on};
use super::{LIMITS, Session, one_line};
use crate::app::ipc::answer;
use crate::app::tty::power::HeadPower;
use crate::backend::tty::lease::LeaseKms as _;
use crate::output::configure::{HeadId, Mode, Power, Shows};
use crate::testkit::client::{ClientLease, LeaseAnswer, TestClient};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::log_capture::capture;
use crate::testkit::tty_journal::TtyEntry;

/// How a head powered on draws its first frame.
const POWERED_ON: [TtyEntry; 3] = [
    TtyEntry::ChainResume,
    TtyEntry::Draw { full: true },
    TtyEntry::Queue { modeset: true },
];

/// The `config.toml` that lists DP-4 for leases.
const DP4_FOR_LEASE: &str = "[lease]\nconnectors = [\"DP-4\"]\n";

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

    /// The machine announces a sleep, and may sleep once every head is off.
    pub(super) fn every_head_to_sleep(&mut self) {
        let (mut logind, delay) = Logind::new();
        self.app.runtime.state_mut().prepare_for_sleep(delay);
        self.until_app("the machine may sleep", |_| logind.is_let_go());
        assert_eq!(self.heads_on(), [], "every head is off");
    }

    /// The driven heads that are on, and whose output, if they show one, clients see lit.
    pub(super) fn heads_on(&self) -> Vec<HeadId> {
        let outputs = &self.app.runtime.state().outputs;
        let on = self.app.heads.iter().filter(|(_, h)| {
            let seen = outputs.get(h.id).is_none_or(|o| o.lit && o.powered);
            h.power == HeadPower::On && seen
        });
        on.map(|(head, _)| head).collect()
    }

    /// Iterates until DP-2 and DP-4 are on and show a frame; the sleep holds neither then.
    fn until_both_are_lit(&mut self, what: &str) {
        self.until_app(what, |s| s.heads_on() == [DP2, DP4]);
        self.until_no_flip_pending(what);
        let heads = self.app.configured.heads();
        let desired = self.app.wishes.desired(heads);
        let mut wanted = heads.iter().filter_map(|head| desired.enabled(head.id));
        assert!(wanted.all(|output| output.power == Power::On), "{what}");
    }

    fn dp4_mirrors(&mut self, source: Option<&str>) {
        let request = Request::OutputMirror {
            output: "DP-4".into(),
            source: source.map(Into::into),
            save: false,
        };
        assert_eq!(answer(&mut self.app, request), Response::Ok(Value::Null));
    }

    /// `outputs.toml` in `dir` asks `asked` of DP-4, and is read again.
    fn dp4_is_to(&mut self, dir: &Path, asked: &str) {
        std::fs::write(dir.join("outputs.toml"), format!("{DESK}{asked}\n")).expect("written");
        self.app.reload_outputs();
    }

    /// `client` leases DP-4, listed for it; `offered` counts the connectors offered to it
    /// before.
    fn dp4_is_leased(&mut self, client: &mut TestClient, offered: usize) -> ClientLease {
        let lease = self.leases(client, offered);
        assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);
        assert!(!self.driven().contains_key(&DP4), "the lessee's");
        lease
    }

    /// DP-4 is taken back from its lessee.
    fn dp4_is_given_back(&mut self, dir: &Path) {
        self.config_is(dir, "");
        self.until_app("DP-4 is driven again", |s| s.driven().contains_key(&DP4));
    }

    /// `config.toml` in `dir` is `config`, and is read again.
    fn config_is(&mut self, dir: &Path, config: &str) {
        std::fs::write(dir.join("config.toml"), config).expect("written");
        let state = self.app.runtime.state_mut();
        state.reload_config().expect("reloaded");
    }

    fn mode_of(&self, head: HeadId) -> Option<Mode> {
        self.app.shown.get(head).map(|shown| shown.mode)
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

/// A head whose mode changed while the machine slept shows a new output, which is lit after
/// the wake as the other's is; one turned off meanwhile is lit once it is turned on again.
#[test]
fn a_head_made_anew_while_the_machine_slept_is_lit_after_it() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(DESK);
    let before = s.driven();

    s.every_head_to_sleep();
    s.dp4_is_to(dir.path(), "mode = \"640x480@60\"");
    assert_eq!(s.mode_of(DP4), Some(mode(640, 480, 60_000)));
    assert_ne!(s.driven()[&DP4].0, before[&DP4].0, "a new output");
    assert_eq!(s.heads_on(), [], "the machine sleeps");
    s.app.runtime.state_mut().resumed_from_sleep();
    s.until_both_are_lit("both are lit after a change of DP-4's mode");

    s.every_head_to_sleep();
    s.dp4_is_to(dir.path(), "enabled = false");
    assert!(!s.driven().contains_key(&DP4));
    s.app.runtime.state_mut().resumed_from_sleep();
    s.until_app("DP-2 is lit", |s| s.heads_on() == [DP2]);
    s.dp4_is_to(dir.path(), "enabled = true");
    s.until_both_are_lit("DP-4 is lit once it is turned on");
    s.end();
}

/// The wake is asked and the head made anew in one iteration of the loop, either first.
#[test]
fn a_head_made_anew_as_the_machine_wakes_is_lit() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);

    s.every_head_to_sleep();
    s.app.runtime.state_mut().resumed_from_sleep();
    s.dp4_mirrors(Some("DP-2"));
    s.until_both_are_lit("DP-4 began to mirror after the wake was asked");

    s.every_head_to_sleep();
    s.dp4_mirrors(None);
    s.app.runtime.state_mut().resumed_from_sleep();
    s.until_both_are_lit("DP-4 ended to mirror before the wake was asked");
    s.end();
}

/// DP-4 begins to mirror while the machine sleeps, or ends to: it is no output of the desktop
/// at the one end, and one the sleep never powered off at the other.
#[test]
fn a_head_that_begins_or_ends_to_mirror_while_the_machine_sleeps_is_lit_after_it() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let shows = |s: &Session| s.app.shown.get(DP4).map(|shown| shown.shows);

    s.every_head_to_sleep();
    s.dp4_mirrors(Some("DP-2"));
    s.app.runtime.state_mut().resumed_from_sleep();
    s.until_both_are_lit("DP-4 mirrors DP-2 after the wake");
    assert_eq!(shows(&s), Some(Shows::Mirror(DP2)));
    s.dp4_mirrors(None);
    s.until_both_are_lit("DP-4 is on the desktop again after the wake");

    s.dp4_mirrors(Some("DP-2"));
    s.until_both_are_lit("DP-4 mirrors DP-2 before the sleep");
    s.every_head_to_sleep();
    s.dp4_mirrors(None);
    s.app.runtime.state_mut().resumed_from_sleep();
    s.until_both_are_lit("DP-4 is on the desktop after the wake");
    assert_eq!(shows(&s), Some(Shows::Desktop));
    s.end();
}

/// DP-4 is let go for a lease only once it is on again after the sleep it was listed in: until
/// then it may as well be in a deep sleep of its own. Leased, it is not the wake's to light, and
/// given back it is lit: at once after the wake, and by the wake during a sleep.
#[test]
fn a_monitor_leased_around_a_sleep_is_lit_once_it_is_given_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(DESK);
    let mut client = s.connect();

    s.every_head_to_sleep();
    s.config_is(dir.path(), DP4_FOR_LEASE);
    s.app.runtime.state_mut().resumed_from_sleep();
    let lease = s.dp4_is_leased(&mut client, 0);
    s.until(&mut client, "DP-2 is lit", |s, _| s.heads_on() == [DP2]);

    s.every_head_to_sleep();
    s.app.runtime.state_mut().resumed_from_sleep();
    s.until(&mut client, "DP-2 is lit again", |s, _| {
        s.heads_on() == [DP2]
    });
    assert_eq!(client.lease_answers(lease), [LeaseAnswer::Granted]);
    assert_eq!(s.app.kms.leased_crtcs().len(), 1, "still the lessee's");
    s.dp4_is_given_back(dir.path());
    s.until_both_are_lit("DP-4 is given back after the wake");

    s.config_is(dir.path(), DP4_FOR_LEASE);
    s.dp4_is_leased(&mut client, 1);
    s.every_head_to_sleep();
    s.dp4_is_given_back(dir.path());
    s.app.runtime.state_mut().resumed_from_sleep();
    s.until_both_are_lit("DP-4 was given back during the sleep");
    s.end();
}

/// DP-4 mirrors DP-2 and has no power of its own, and does not come on as DP-2 does after the
/// sleep, or by the input that ends an idle time: the next input asks it on again.
#[test]
fn a_mirror_refused_as_its_source_wakes_is_asked_on_again() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    s.dp4_mirrors(Some("DP-2"));
    s.until_both_are_lit("DP-4 mirrors DP-2");

    for idle in [false, true] {
        if idle {
            s.app.runtime.state_mut().dpms_idle();
            s.until_app("the heads are off", |s| s.heads_on().is_empty());
        } else {
            s.every_head_to_sleep();
        }
        let dp4 = s.app.heads.get_mut(DP4).expect("DP-4 is driven");
        let chain = dp4.output.presenter_mut().chain_mut().inner_mut();
        chain.fail_next_resume();
        if idle {
            s.app.runtime.state_mut().wake_outputs();
        } else {
            s.app.runtime.state_mut().resumed_from_sleep();
        }
        s.until_app("DP-2 is lit", |s| s.heads_on() == [DP2]);
        s.run_for(Duration::from_millis(50));
        assert_eq!(s.heads_on(), [DP2], "idle {idle}: DP-4 did not come on");

        s.app.runtime.state_mut().wake_outputs();
        s.until_both_are_lit("DP-4 is asked on again");
    }
    s.end();
}

/// DP-4 went while the machine slept with another VT shown: the activation that ends the
/// sleep finds it gone, and it is lit when it comes back.
#[test]
fn a_head_that_went_while_the_machine_slept_is_lit_once_it_is_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);

    s.every_head_to_sleep();
    s.pause();
    s.app.kms.set_connected(DP4.0, false);
    s.activate();
    s.until_app("DP-4 is let go, and DP-2 lit", |s| {
        !s.driven().contains_key(&DP4) && s.heads_on() == [DP2]
    });
    s.app.kms.set_connected(DP4.0, true);
    s.udev.connectors_changed();
    s.until_both_are_lit("DP-4 is back");
    s.end();
}

/// The GPU is busy as DP-4 is made anew while the machine sleeps, and still as it wakes: DP-4
/// could be lit neither then nor by the wake, and is by a later try, once the GPU has room.
#[test]
fn a_head_that_finds_the_gpu_busy_around_the_wake_is_lit() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(DESK);
    let gpu = s.app.runtime.renderer_mut().gpu().clone();

    s.every_head_to_sleep();
    let recorded = gpu.begin_submission().expect("a submission");
    s.dp4_is_to(dir.path(), "mode = \"640x480@60\"");
    assert!(!s.driven().contains_key(&DP4), "no frame lights it");
    s.app.runtime.state_mut().resumed_from_sleep();
    s.run_for(Duration::from_millis(200));
    assert!(!s.driven().contains_key(&DP4));
    drop(recorded);
    drop(gpu);
    s.until_both_are_lit("DP-4 is lit once the GPU has room");
    assert_eq!(s.mode_of(DP4), Some(mode(320, 240, 60_000)), "as it was");
    s.end();
}

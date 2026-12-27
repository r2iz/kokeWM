// SPDX-License-Identifier: GPL-3.0-or-later
//! CP-M6-2 E1's reviewer's note (2), J-3929: after a configuration's own rollback drove heads
//! again in the modes they had (KMS refused a head on the way), the app shows each head as
//! it is driven, whoever configured: kokectl's change (which then asks the power the app
//! wants of a head the rollback lit at its next change, J-3932), the activation, and a
//! hotplug (whose configuration goes on from there). Here DP-2 or DP-4 is powered off, and
//! the rollback lights it again. A head the rollback drove again because the GPU was busy
//! (ADR-008 decision 7) gets what the app wants of it by a later try, and stays lit meanwhile.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::rc::Rc;
use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_ipc::{Request, Response, Value};

use super::output_change::{DESK, DP2, DP4, HDMI, heads, mode, on};
use super::{LIMITS, Session};
use crate::app::ipc::answer;
use crate::app::output_change::{OutputChange, OutputChangeError, OutputSet, PowerChange};
use crate::app::power::PowerAsk;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::tty::outputs::ScanoutModifiers;
use crate::output::configure::{HeadId, Mode, Power, Shows};
use crate::testkit::fake_scanout::DrawFailure;
use crate::testkit::fake_tty::mode_facts;
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::testkit::tty_journal::{DeviceState, TtyJournal};

/// [`DESK`] with DP-2 at 30 Hz and DP-4 in 640x480 to its right.
const ELSEWHERE: &str = r#"[[output]]
match = { connector = "HDMI-A-2" }
enabled = false

[[output]]
match = { make = "IOC", model = "27M2V" }
mode = "600x360@30"
position = [0, 0]

[[output]]
match = { connector = "DP-4" }
mode = "640x480@60"
position = [600, 0]
"#;

/// Whether a configuration of `log` drove the heads again as they were after KMS refused one.
fn rolled_back(log: &CapturedLog) -> bool {
    !log.lines("KMS refused a head; driving the heads as they were")
        .is_empty()
}

/// For each next chain of DP-4, whether its first frame finds the GPU busy (once none is left,
/// none does).
type BusyChains = Rc<RefCell<VecDeque<bool>>>;

/// [`on`] of [`DESK`], with DP-4's `busy`.
fn on_a_busy_desk(busy: &BusyChains) -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("outputs.toml"), DESK).expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path");
    let cfg = super::config(&["--config-dir", path]);
    let journal = TtyJournal::new();
    let (mut parts, validation) =
        super::parts_on(&cfg, LIMITS, &journal, DeviceState::new(), heads());
    let busy = Rc::clone(busy);
    parts.chains = super::chains_then(parts.chains, move |connector, mut chain| {
        if connector == DP4.0 && busy.borrow_mut().pop_front() == Some(true) {
            chain.fail_next_draw(DrawFailure::GpuBusy);
        }
        Ok(chain)
    });
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");
    (s, dir)
}

impl Session {
    /// Powers the head on connector `name` off, through kokectl's change.
    fn power_off(&mut self, name: &str) {
        self.app
            .power_outputs(&PowerChange {
                outputs: OutputSet::One(name.into()),
                power: Power::Off,
            })
            .expect("powered off");
        self.until_no_flip_pending("the head is turned off");
    }

    /// The power the app shows `head` in, and whether it is driven on.
    fn power_shown_and_driven(&self, head: HeadId) -> (Power, bool) {
        let shown = self.app.shown.get(head).expect("shown").power;
        (shown, self.app.head_on(head))
    }

    /// The refresh the app shows `head` in, and the one its output is driven in.
    fn refresh_shown_and_driven(&self, head: HeadId) -> (u32, i32) {
        let shown = self.app.shown.get(head).expect("shown").mode.refresh_mhz;
        (shown, self.refresh_of(head))
    }
}

/// kokectl's change of DP-4's mode, powered off, and KMS refuses its chain in it: refused, and
/// DP-4, lit by the rollback, is shown on (the app still wants it off); kokectl's next change
/// (of DP-2) powers it off, with no modeset of its own.
#[test]
fn kokectls_change_shows_a_head_its_rollback_lit_as_on() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    s.power_off("DP-4");
    s.app.kms.refuse_prepared_chains(DP4.0);
    let change = OutputChange {
        output: "DP-4".into(),
        settings: OutputSettings {
            mode: Some(ModeSpec {
                width: 640,
                height: 480,
                refresh_mhz: Some(60_000),
            }),
            ..OutputSettings::default()
        },
        save: false,
    };

    let refused = s.app.change_output(&change);
    s.until_no_flip_pending("the rollback's frames are flipped");

    assert!(
        matches!(refused, Err(OutputChangeError::Refused(_))),
        "{refused:?}"
    );
    assert_eq!(s.power_shown_and_driven(DP4), (Power::On, true));
    assert_eq!(s.refresh_shown_and_driven(DP4), (60_000, 60_000));
    assert_eq!(
        s.app.desired.get(DP4).expect("wanted").power,
        Power::Off,
        "the app still wants it off"
    );

    s.app.kms.accept_chains(DP4.0);
    let scaled = OutputChange {
        output: "DP-2".into(),
        settings: OutputSettings {
            scale: Some(koke_geom::Scale120::from_wire(180).expect("1.5")),
            ..OutputSettings::default()
        },
        save: false,
    };
    s.app.change_output(&scaled).expect("DP-2's scale changes");
    s.until_no_flip_pending("the change's frames are flipped");
    assert_eq!(s.power_shown_and_driven(DP4), (Power::Off, false));
    assert_eq!(s.app.desired, s.app.shown);
    s.end();
}

/// While another VT is shown, a reload of `outputs.toml` asks DP-2 (powered off) at 30 Hz and
/// DP-4 in 640x480; at the activation KMS refuses every chain of DP-4 in it (so does the
/// drive one head at a time after): DP-2, lit again by the rollback in its 60 Hz, is shown
/// on and in 60 Hz, as driven.
#[test]
fn the_activation_shows_a_head_its_rollback_lit_as_on() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(DESK);
    s.power_off("DP-2");
    s.pause();
    fs::write(dir.path().join("outputs.toml"), ELSEWHERE).expect("written");
    s.app.reload_outputs();
    s.app
        .kms
        .refuse_chains_in(DP4.0, mode_facts(640, 480, 60_000, false));

    let ((), log) = capture(|| {
        s.activate();
        s.until_no_flip_pending("the activation's frames are flipped");
    });
    assert!(rolled_back(&log), "the configuration rolled back");

    assert_eq!(s.power_shown_and_driven(DP2), (Power::On, true));
    assert_eq!(s.refresh_shown_and_driven(DP2), (60_000, 60_000));
    assert_eq!(s.refresh_shown_and_driven(DP4), (60_000, 60_000));
    assert_eq!(
        s.app.desired.get(DP2).expect("wanted").power,
        Power::Off,
        "the app still wants it off"
    );
    s.end();
}

/// A hotplug (HDMI-A-2 unplugged and plugged again) reads `outputs.toml` again, which asks
/// DP-2 (powered off for the idleness) at 30 Hz and DP-4 in 640x480, and KMS refuses every chain
/// of DP-4 in it: the rollback lights DP-2 again in its 60 Hz, and the hotplug's configuration
/// goes on from the heads as driven: DP-4 stays off, for DP-2 shows the desktop once the user is
/// back, and DP-2 is made in its 30 Hz and powered off, as shown.
#[test]
fn a_hotplug_goes_on_from_the_heads_its_rollback_drove() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(DESK);
    let monitor = s.app.monitor_of("DP-2").expect("connected");
    (s.app.power_monitors(&[(monitor, PowerAsk::IdleOff)], false)).expect("powered off");
    s.until_no_flip_pending("the head is turned off");
    fs::write(dir.path().join("outputs.toml"), ELSEWHERE).expect("written");
    s.app
        .kms
        .refuse_chains_in(DP4.0, mode_facts(640, 480, 60_000, false));
    let known = |s: &Session| s.app.configured.heads().iter().any(|h| h.id == HDMI);
    let ((), log) = capture(|| {
        for connected in [false, true] {
            s.app.kms.set_connected(HDMI.0, connected);
            s.udev.connectors_changed();
            s.until_app("the hotplug is carried out", |s| known(s) == connected);
        }
        s.until_no_flip_pending("the hotplug's frames are flipped");
    });
    assert!(rolled_back(&log), "the configuration rolled back");

    assert_eq!(s.power_shown_and_driven(DP2), (Power::Off, false));
    assert_eq!(s.refresh_shown_and_driven(DP2), (30_000, 30_000));
    assert!(
        s.app.shown.get(DP4).is_none_or(|o| !o.enabled) && !s.app.heads.ids().contains(&DP4),
        "DP-4 stays off"
    );
    s.end();
}

impl Session {
    /// While another VT is shown, `outputs.toml` in `dir` asks `asked` of DP-4 and is read
    /// again; then the session is activated.
    fn dp4_is_asked_while_away(&mut self, dir: &tempfile::TempDir, asked: &str) {
        self.pause();
        let text = format!("{DESK}{asked}\n");
        fs::write(dir.path().join("outputs.toml"), text).expect("written");
        self.app.reload_outputs();
        self.activate();
    }

    fn mode_of_dp4(&self) -> Mode {
        self.app.shown.get(DP4).expect("shown").mode
    }
}

/// The activation gives DP-4 the mode asked meanwhile, whose first frame finds the GPU busy, as
/// does the next try's: DP-4 stays lit in the mode it was in, and the try after that gives it the
/// new one. Powered off, it is off again from the first try on, though the rollback lit it.
#[test]
fn a_head_whose_new_mode_finds_the_gpu_busy_stays_lit_until_it_has_it() {
    let _slot = GpuSlot::acquire();
    for power in [Power::On, Power::Off] {
        let busy = BusyChains::default();
        let (mut s, dir) = on_a_busy_desk(&busy);
        let was = s.mode_of_dp4();
        if power == Power::Off {
            s.power_off("DP-4");
        }
        // The new mode's chain, then the rollback's, twice.
        busy.borrow_mut().extend([true, false, true, false]);

        s.dp4_is_asked_while_away(&dir, "mode = \"640x480@60\"");

        assert_eq!(s.mode_of_dp4(), was, "{power:?}");
        assert!(s.app.fd_retry_timer.is_armed(), "{power:?}");
        s.until_app("the first try", |s| {
            assert!(s.driven().contains_key(&DP4), "{power:?}: driven");
            busy.borrow().is_empty()
        });
        assert_eq!(s.mode_of_dp4(), was, "{power:?}");
        let shown = (power, power == Power::On);
        assert_eq!(s.power_shown_and_driven(DP4), shown);
        s.until_app("DP-4 is in the mode wanted", |s| {
            assert!(s.driven().contains_key(&DP4), "{power:?}: driven");
            s.mode_of_dp4() == mode(640, 480, 60_000)
        });
        assert!(!s.app.fd_retry_timer.is_armed(), "{power:?}");
        assert_eq!(s.app.shown, s.app.desired, "{power:?}");
        assert_eq!(s.power_shown_and_driven(DP4), shown);
        s.until_no_flip_pending("the frames are flipped");
        s.end();
    }
}

/// As above, but KMS refuses the new mode once the GPU has room: DP-4 stays lit as it was.
#[test]
fn a_head_whose_new_mode_kms_refuses_at_a_later_try_stays_lit() {
    let _slot = GpuSlot::acquire();
    let busy = BusyChains::default();
    let (mut s, dir) = on_a_busy_desk(&busy);
    let was = s.mode_of_dp4();
    busy.borrow_mut().extend([true, false]);

    s.dp4_is_asked_while_away(&dir, "mode = \"640x480@60\"");
    let refused = mode_facts(640, 480, 60_000, false);
    s.app.kms.refuse_chains_in(DP4.0, refused);
    let ((), log) = capture(|| {
        s.until_app("the try", |s| !s.app.fd_retry_timer.is_armed());
    });

    let kept = log.lines("the head cannot be driven as wanted; it stays as it was");
    assert_eq!(kept.len(), 1, "{log:?}");
    assert_eq!(s.mode_of_dp4(), was);
    assert_eq!(s.power_shown_and_driven(DP4), (Power::On, true));
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// DP-4 stays lit without the mode wanted of it, for which the GPU is busy, or which KMS refused
/// at a later try: every head is powered off and on all the same, DP-4 in the mode it is in.
#[test]
fn a_head_owed_a_mode_keeps_no_head_from_its_power() {
    let _slot = GpuSlot::acquire();
    for kms_refuses in [false, true] {
        let busy = BusyChains::default();
        let (mut s, dir) = on_a_busy_desk(&busy);
        let was = s.mode_of_dp4();
        busy.borrow_mut().extend([true, false]);
        s.dp4_is_asked_while_away(&dir, "mode = \"640x480@60\"");
        if kms_refuses {
            let refused = mode_facts(640, 480, 60_000, false);
            s.app.kms.refuse_chains_in(DP4.0, refused);
            s.until_app("the try", |s| !s.app.fd_retry_timer.is_armed());
        } else {
            busy.borrow_mut().push_back(true);
        }

        for (on, power) in [(false, Power::Off), (true, Power::On)] {
            s.power_all(on);
            for head in [DP2, DP4] {
                let shown = s.power_shown_and_driven(head);
                assert_eq!(shown, (power, on), "{head:?}, KMS refuses: {kms_refuses}");
            }
            assert_eq!(s.mode_of_dp4(), was);
            s.until_no_flip_pending("the heads' power is as asked");
        }
        s.end();
    }
}

/// The activation turns DP-4 on, which finds the GPU busy: nobody asks for it again, and a later
/// try lights it.
#[test]
fn a_head_the_activation_turns_on_while_the_gpu_is_busy_is_lit_later() {
    let _slot = GpuSlot::acquire();
    let busy = BusyChains::default();
    let (mut s, dir) = on_a_busy_desk(&busy);
    s.dp4_is_asked_while_away(&dir, "enabled = false");
    assert!(!s.driven().contains_key(&DP4));

    busy.borrow_mut().push_back(true);
    s.dp4_is_asked_while_away(&dir, "enabled = true");

    assert!(!s.driven().contains_key(&DP4));
    s.until_app("DP-4 is lit", |s| s.driven().contains_key(&DP4));
    assert_eq!(s.app.shown, s.app.desired);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// The activation can light neither DP-4, for which the GPU is busy, nor HDMI-A-2, which KMS
/// refuses for good. Another VT is shown again as DP-4's next try comes: it is made once the
/// session is back, whose own configuration HDMI-A-2 fails.
#[test]
fn a_try_that_came_while_another_vt_was_shown_is_made_after_it() {
    let _slot = GpuSlot::acquire();
    let busy = BusyChains::default();
    let (mut s, dir) = on_a_busy_desk(&busy);
    s.dp4_is_asked_while_away(&dir, "enabled = false");
    for modifiers in [ScanoutModifiers::Explicit, ScanoutModifiers::Implicit] {
        s.app.kms.refuse_chains(HDMI.0, modifiers);
    }
    s.app.kms.refuse_prepared_chains(HDMI.0);
    busy.borrow_mut().push_back(true);
    s.pause();
    let every_head = DESK.replace("enabled = false\n", "");
    fs::write(dir.path().join("outputs.toml"), every_head).expect("written");
    s.app.reload_outputs();
    s.activate();
    assert!(!s.driven().contains_key(&DP4));
    assert!(s.app.fd_retry_timer.is_armed());

    s.pause();
    s.run_for(Duration::from_millis(1100));
    s.activate();

    s.until_app("DP-4 is lit", |s| s.driven().contains_key(&DP4));
    assert!(!s.driven().contains_key(&HDMI), "KMS refuses it");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// KMS leaves DP-2 dark for good, and DP-4, which mirrored it, is to show the desktop instead:
/// the GPU is busy for its first frame as that, and a later try makes it so.
#[test]
fn a_mirror_whose_source_went_dark_becomes_an_output_though_the_gpu_was_busy() {
    let _slot = GpuSlot::acquire();
    let busy = BusyChains::default();
    let (mut s, _dir) = on_a_busy_desk(&busy);
    let begins = Request::OutputMirror {
        output: "DP-4".into(),
        source: Some("DP-2".into()),
        save: false,
    };
    assert_eq!(answer(&mut s.app, begins), Response::Ok(Value::Null));
    s.until_no_flip_pending("DP-4 mirrors DP-2");
    let shows = |s: &Session| s.app.shown.get(DP4).expect("shown").shows;
    assert_eq!(shows(&s), Shows::Mirror(DP2));

    for modifiers in [ScanoutModifiers::Explicit, ScanoutModifiers::Implicit] {
        s.app.kms.refuse_chains(DP2.0, modifiers);
    }
    s.app.kms.refuse_prepared_chains(DP2.0);
    let slower = OutputChange {
        output: "DP-2".into(),
        settings: OutputSettings {
            mode: Some(ModeSpec {
                width: 600,
                height: 360,
                refresh_mhz: Some(30_000),
            }),
            ..OutputSettings::default()
        },
        save: false,
    };
    s.app.change_output(&slower).expect_err("KMS refuses DP-2");
    assert!(!s.driven().contains_key(&DP2), "DP-2 is dark");
    busy.borrow_mut().extend([true, false]);

    s.until_app("DP-4 shows the desktop", |s| {
        s.driven().contains_key(&DP4) && shows(s) == Shows::Desktop
    });

    assert!(busy.borrow().is_empty(), "the GPU was busy for it once");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

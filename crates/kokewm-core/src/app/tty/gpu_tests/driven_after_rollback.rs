// SPDX-License-Identifier: GPL-3.0-or-later
//! CP-M6-2 E1's reviewer's note (2), J-3929: after a configuration's own rollback drove heads
//! again in the modes they had (KMS refused a head on the way), the app shows each head as
//! it is driven, whoever configured: kokectl's change (which then asks the power the app
//! wants of a head the rollback lit at its next change, J-3932), the activation, and a
//! hotplug (whose configuration goes on from there). Here DP-2 or DP-4 is powered off, and
//! the rollback lights it again.

use std::fs;

use koke_gpu::testing::GpuSlot;

use super::Session;
use super::output_change::{DESK, DP2, DP4, HDMI, on};
use crate::app::output_change::{OutputChange, OutputChangeError, OutputSet, PowerChange};
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::output::configure::{HeadId, Power};
use crate::testkit::fake_tty::mode_facts;
use crate::testkit::log_capture::{CapturedLog, capture};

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
/// DP-2 (powered off) at 30 Hz and DP-4 in 640x480, and KMS refuses every chain of DP-4 in
/// it: the rollback lights DP-2 again in its 60 Hz, and the hotplug's configuration goes on
/// from the heads as driven: DP-4 stays off, DP-2 is made in its 30 Hz and powered off, as
/// shown.
#[test]
fn a_hotplug_goes_on_from_the_heads_its_rollback_drove() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(DESK);
    s.power_off("DP-2");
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

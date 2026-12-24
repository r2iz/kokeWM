// SPDX-License-Identifier: GPL-3.0-or-later
//! m6-plan 4.13 (3.18–3.22; ADR-030 decisions 16, 17, 19, 20) L2: a change of every head, as
//! an output-management client asks it, on this machine's heads on the fake KMS device. It
//! is applied whole, or refused with nothing touched, or put back whole from what was
//! applied; the candidate is never what the app wants unless it was applied whole, so a
//! reload of `outputs.toml` or a later change does not bring it back; it never sets a
//! color, and is never saved. The adoption of a head the change lights reads the candidate,
//! that of a head the put-back lights again the wishes from before (CP-M6-0 P2-01). A `test`
//! TESTs once and changes nothing. Each configuration turn tells how long it held the loop
//! (and the input with it).

use std::fs;
use std::time::Duration;

use koke_geom::{Point, Scale120};
use koke_gpu::testing::GpuSlot;
use smithay::reexports::rustix::io::Errno;
use tracing::Level;

use super::heads::{desk, small};
use super::{LIMITS, Session, one_line};
use crate::app::output_change::{
    HeadMode, HeadScale, HeadSettings, HeadWanted, HeadsBackend as _, HeadsChange,
    HeadsChangeFailure, HeadsChangeOutcome, HeadsChangeRefusal, OutputChange, OutputSet,
    PowerChange,
};
use crate::app::output_config::Step;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::color::writer::CommitMode;
use crate::output::configure::{DesiredColor, HeadId, Mode, PlanError, Power};
use crate::output::drm::ScanoutDepth;
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_tty::{ConfigRefusal, mode_facts};
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::testkit::tty_journal::TtyEntry;

pub(super) const HDMI: HeadId = HeadId(548);
pub(super) const DP2: HeadId = HeadId(521);
pub(super) const DP4: HeadId = HeadId(535);

/// HDMI-A-2 off, DP-2 at the origin in 600x360 at 60 Hz, DP-4 to its right.
pub(super) const DESK: &str = r#"[[output]]
match = { connector = "HDMI-A-2" }
enabled = false

[[output]]
match = { make = "IOC", model = "27M2V" }
mode = "600x360@60"
position = [0, 0]

[[output]]
match = { connector = "DP-4" }
position = [600, 0]
"#;

/// [`DESK`] with DP-2 in HDR.
pub(super) const HDR_DESK: &str = r#"[[output]]
match = { connector = "HDMI-A-2" }
enabled = false

[[output]]
match = { make = "IOC", model = "27M2V" }
mode = "600x360@60"
position = [0, 0]
hdr = true

[[output]]
match = { connector = "DP-4" }
position = [600, 0]
"#;

/// This machine's three heads: DP-2 offering 600x360 at 60 Hz (preferred), 30 Hz and
/// 143.998 Hz, DP-4 320x240 (preferred) and 640x480.
pub(super) fn heads() -> Vec<HeadFacts> {
    let mut heads = desk();
    heads[1].connector.modes = vec![
        mode_facts(600, 360, 60_000, true),
        mode_facts(600, 360, 30_000, false),
        mode_facts(600, 360, 143_998, false),
    ];
    heads[2] = HeadFacts::read(small(heads[2].connector.clone(), 320, 240), None);
    heads[2]
        .connector
        .modes
        .push(mode_facts(640, 480, 60_000, false));
    heads
}

/// A session on [`heads`] whose `outputs.toml` is `outputs`, in the directory it returns.
pub(super) fn on(outputs: &str) -> (Session, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("outputs.toml"), outputs).expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path");
    let mut s = Session::start_heads(&["--config-dir", path], LIMITS, heads());
    s.until_no_flip_pending("the first frames are flipped");
    (s, dir)
}

pub(super) fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
    Mode {
        size: koke_geom::Size::new(w, h).expect("a size"),
        refresh_mhz,
    }
}

/// Enabled, with `settings`.
fn enabled(settings: HeadSettings) -> HeadWanted {
    HeadWanted::Enabled(settings)
}

/// Enabled, in `mode`.
fn in_mode(mode: Mode) -> HeadSettings {
    HeadSettings {
        mode: Some(HeadMode::Listed(mode)),
        ..HeadSettings::default()
    }
}

/// At `(x, y)`.
fn at(x: i32, y: i32) -> HeadSettings {
    HeadSettings {
        position: Some(Point::new(x, y)),
        ..HeadSettings::default()
    }
}

impl Session {
    /// The change of every connected head: `asks` for those it names, the others as they
    /// are shown (enabled with nothing set, or disabled).
    pub(super) fn heads_change(&self, asks: &[(HeadId, HeadWanted)]) -> HeadsChange {
        let heads = self
            .app
            .configured
            .heads()
            .iter()
            .map(|head| {
                let wanted = asks
                    .iter()
                    .find(|(id, _)| *id == head.id)
                    .map(|&(_, wanted)| wanted)
                    .unwrap_or_else(|| {
                        if self.app.shown.get(head.id).is_some_and(|o| o.enabled) {
                            enabled(HeadSettings::default())
                        } else {
                            HeadWanted::Disabled
                        }
                    });
                (head.identity.clone(), wanted)
            })
            .collect();
        HeadsChange { heads }
    }

    /// What the app wants, shows and wishes, to be compared whole.
    pub(super) fn outputs_state(&self) -> (String, String, String) {
        (
            format!("{:?}", self.app.wishes),
            format!("{:?}", self.app.desired),
            format!("{:?}", self.app.shown),
        )
    }

    /// Where `head` is shown, and its mode, as the app shows it.
    fn shown_at(&self, head: HeadId) -> (i32, i32, Mode, Scale120) {
        let shown = self.app.shown.get(head).expect("shown");
        (
            shown.position.x(),
            shown.position.y(),
            shown.mode,
            shown.scale,
        )
    }
}

/// The journal's modesets and chains made or let go.
fn kms_changes(entries: &[TtyEntry]) -> Vec<&TtyEntry> {
    entries
        .iter()
        .filter(|e| {
            matches!(
                e,
                TtyEntry::CrtcOff(_)
                    | TtyEntry::CreateChain { .. }
                    | TtyEntry::Queue { modeset: true }
            )
        })
        .collect()
}

/// Where each adoption of the head on `connector` put its output, oldest first.
fn adoptions(log: &CapturedLog, connector: &str) -> Vec<(String, String)> {
    log.lines("the head shows an output")
        .into_iter()
        .filter(|line| line.field("connector") == Some(connector))
        .map(|line| {
            (
                line.field("x").unwrap_or_default().to_owned(),
                line.field("y").unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// m6-plan 3.18 "全部が当たったときだけ候補を確定": DP-4 in its other mode at another place
/// (lower, and next to DP-2 at DP-2's new scale: the outputs are packed without gaps, as
/// `outputs.toml`'s are), DP-2 at another scale, HDMI-A-2 left off: applied whole, what the
/// app wants and shows is the change, DP-4's adoption put its output where the change asked
/// (the candidate, which the configuration reads: P-02), and `outputs.toml` is not written.
#[test]
fn a_change_of_every_head_applies_whole_and_is_not_saved() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(DESK);
    let change = s.heads_change(&[
        (
            DP4,
            enabled(HeadSettings {
                position: Some(Point::new(400, 50)),
                ..in_mode(mode(640, 480, 60_000))
            }),
        ),
        (
            DP2,
            enabled(HeadSettings {
                scale: Some(HeadScale::Scale(Scale120::from_wire(180).expect("1.5"))),
                ..HeadSettings::default()
            }),
        ),
        (HDMI, HeadWanted::Disabled),
    ]);

    let (outcome, log) = capture(|| s.app.change_heads(&change));

    assert!(
        matches!(outcome, HeadsChangeOutcome::Applied),
        "{outcome:?}"
    );
    assert_eq!(
        s.shown_at(DP4),
        (400, 50, mode(640, 480, 60_000), Scale120::ONE)
    );
    assert_eq!(s.shown_at(DP2).3.wire().get(), 180);
    assert!(s.app.shown.get(HDMI).is_some_and(|o| !o.enabled));
    assert_eq!(s.app.desired, s.app.shown, "the app wants what it shows");
    assert_eq!(
        s.app.wanted(&s.app.wishes, &s.app.shown),
        s.app.desired,
        "the wishes are the change"
    );
    assert_eq!(
        adoptions(&log, "DP-4"),
        [("400".to_owned(), "50".to_owned())]
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        DESK,
        "nothing is saved"
    );
    s.until_no_flip_pending("the new mode's first frame is flipped");
    s.end();
}

/// m6-plan 3.19 and 3.22: KMS refuses the configuration's TEST: refused, no modeset and no
/// chain, and the app wants, shows and wishes what it did.
#[test]
fn a_change_kms_refuses_is_refused_and_changes_nothing() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let before = s.outputs_state();
    s.app.kms.refuse_configurations(ConfigRefusal::Mode {
        connector: DP4.0,
        mode: mode_facts(640, 480, 60_000, false),
    });
    let change = s.heads_change(&[
        (DP4, enabled(in_mode(mode(640, 480, 60_000)))),
        (DP2, enabled(at(0, 100))),
    ]);
    s.journal.take();

    let outcome = s.app.change_heads(&change);

    assert!(
        matches!(
            outcome,
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Test(_))
        ),
        "{outcome:?}"
    );
    let entries = s.journal.take();
    assert!(kms_changes(&entries).is_empty(), "{entries:?}");
    assert_eq!(s.outputs_state(), before);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m6-plan 2.1 の 4 "2 番目の head の当ての失敗": KMS takes the TEST, then refuses DP-4's
/// chain in its new mode: every head is back as it was (DP-2 where it was, though its move
/// alone needed no KMS), the change is rolled back, and neither a reload of `outputs.toml`
/// nor a later change of DP-2 brings the candidate back.
#[test]
fn a_head_kms_refuses_on_the_way_rolls_every_head_back() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let before = s.outputs_state();
    let dp4 = s.shown_at(DP4);
    s.app.kms.refuse_prepared_chains(DP4.0);
    let change = s.heads_change(&[
        (DP2, enabled(at(0, 100))),
        (DP4, enabled(in_mode(mode(640, 480, 60_000)))),
    ]);

    let (outcome, log) = capture(|| s.app.change_heads(&change));

    assert!(
        matches!(
            &outcome,
            HeadsChangeOutcome::RolledBack(HeadsChangeFailure::Head { head: DP4, .. })
        ),
        "{outcome:?}"
    );
    let failed = one_line(&log, "the heads change was rolled back");
    assert_eq!(failed.level, Level::ERROR);
    assert_eq!(s.outputs_state(), before);
    assert_eq!(s.shown_at(DP4), dp4);
    assert_eq!((s.shown_at(DP2).0, s.shown_at(DP2).1), (0, 0));

    s.app.reload_outputs();
    let scaled = crate::app::output_change::OutputChange {
        output: "DP-2".into(),
        settings: OutputSettings {
            scale: Some(Scale120::from_wire(240).expect("2")),
            ..OutputSettings::default()
        },
        save: false,
    };
    s.app.change_output(&scaled).expect("DP-2's scale changes");
    assert_eq!(
        s.shown_at(DP4).2,
        dp4.2,
        "the candidate's mode of DP-4 is not brought back"
    );
    assert_eq!((s.shown_at(DP2).0, s.shown_at(DP2).1), (0, 0));
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// CP-M6-2 E1-1: DP-2, powered off, and DP-4 are made anew in other modes, and KMS
/// refuses DP-4's chain: the configuration drives both heads again in their modes, which
/// lights DP-2 (a modeset makes a head on), so the change powers it off again before it
/// answers that every head is back as it was; the app shows and wants it off.
#[test]
fn a_rollback_powers_a_head_that_was_off_off_again() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    s.app
        .power_outputs(&PowerChange {
            outputs: OutputSet::One("DP-2".into()),
            power: Power::Off,
        })
        .expect("DP-2 is powered off");
    s.until_no_flip_pending("DP-2 is turned off");
    assert!(!s.app.head_on(DP2));
    let before = s.outputs_state();
    s.app.kms.refuse_prepared_chains(DP4.0);
    let change = s.heads_change(&[
        (DP2, enabled(in_mode(mode(600, 360, 30_000)))),
        (DP4, enabled(in_mode(mode(640, 480, 60_000)))),
    ]);
    s.journal.take();

    let outcome = s.app.change_heads(&change);
    s.until_no_flip_pending("the put-back's first frames are flipped");

    assert!(
        matches!(
            &outcome,
            HeadsChangeOutcome::RolledBack(HeadsChangeFailure::Head { head: DP4, .. })
        ),
        "{outcome:?}"
    );
    assert!(!s.app.head_on(DP2), "DP-2 is off as it was");
    let entries = s.journal.take();
    let made_again = entries
        .iter()
        .rposition(|e| matches!(e, TtyEntry::CreateChain { .. }))
        .expect("the heads are made again");
    assert!(
        entries[made_again..].contains(&TtyEntry::TurnOff),
        "DP-2 is turned off after it was made again: {entries:?}"
    );
    assert_eq!(s.app.shown.get(DP2).expect("shown").power, Power::Off);
    assert_eq!(s.outputs_state(), before);
    s.end();
}

/// CP-M6-2 E1-1: DP-2, in HDR, is turned off by the change and KMS refuses DP-4's chain; the
/// configuration drives DP-2 again, but the driver keeps its connector SDR, so its color is
/// written in SDR (the adoption falls back): the rollback could not give DP-2 its HDR back,
/// so it failed, the app shows DP-2 in SDR and no longer wants HDR of it.
#[test]
fn a_rollback_that_cannot_give_a_head_its_hdr_back_fails_and_drops_that_color() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(HDR_DESK);
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    s.app.kms.refuse_prepared_chains(DP4.0);
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .keep_value(dp2::CONNECTOR, dp2::COLORSPACE, 0);
    let change = s.heads_change(&[
        (DP2, HeadWanted::Disabled),
        (DP4, enabled(in_mode(mode(640, 480, 60_000)))),
    ]);

    let (outcome, log) = capture(|| s.app.change_heads(&change));
    s.until_no_flip_pending("the put-back's first frames are flipped");

    assert!(
        matches!(
            &outcome,
            HeadsChangeOutcome::RollbackFailed {
                cause: HeadsChangeFailure::Head { head: DP4, .. },
                off,
            } if off.is_empty()
        ),
        "{outcome:?}"
    );
    let failed = one_line(&log, "the heads change could not be rolled back");
    assert_eq!(failed.level, Level::ERROR);
    assert_eq!(s.refresh_of(DP2), 60_000, "the mode from before");
    assert!(!s.shows_hdr(DP2).0, "DP-2 shows SDR");
    let h = s.app.heads.get(DP2).expect("DP-2 is driven");
    assert_eq!(
        h.hdr.desired(),
        h.hdr.colors().sdr(),
        "its driver drives SDR"
    );
    assert_eq!(
        s.app.shown.get(DP2).expect("shown").color,
        DesiredColor::Sdr
    );
    assert_eq!(
        s.app.desired.get(DP2).expect("wanted").color,
        DesiredColor::Sdr,
        "HDR is no longer wanted"
    );
    assert_eq!(s.app.desired, s.app.shown);
    assert_eq!(
        s.app.wanted(&s.app.wishes, &s.app.shown),
        s.app.desired,
        "the wishes keep SDR"
    );
    s.end();
}

/// CP-M6-2 E1's reviewer's note (1): DP-2 shows HDR at 143.998 Hz, which `config.toml`
/// allowed, and is powered off; a reload lowers the limit to 60 Hz. A change makes DP-2 anew
/// in its 30 Hz and KMS refuses DP-4's chain: the configuration drives DP-2 again at
/// 143.998 Hz, lit, and SDR (its connector is kept SDR). The put-back cannot give it HDR at
/// 143.998 Hz, which the rules refuse now, and does the rest: DP-2 is off again, the put-back
/// failed, and HDR is no longer wanted of DP-2 (the app wants what it shows).
#[test]
fn a_put_back_the_rules_refuse_hdr_of_still_puts_the_power_back() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let config = dir.path().join("config.toml");
    fs::write(&config, "[outputs]\nhdr_max_refresh_hz = 144\n").expect("written");
    fs::write(
        dir.path().join("outputs.toml"),
        HDR_DESK.replace("600x360@60", "600x360@143.998"),
    )
    .expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path");
    let mut s = Session::start_heads(&["--config-dir", path], LIMITS, heads());
    s.until_no_flip_pending("the first frames are flipped");
    assert_eq!(s.refresh_of(DP2), 143_998);
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    s.app
        .power_outputs(&PowerChange {
            outputs: OutputSet::One("DP-2".into()),
            power: Power::Off,
        })
        .expect("DP-2 is powered off");
    s.until_no_flip_pending("DP-2 is turned off");
    fs::write(&config, "[outputs]\nhdr_max_refresh_hz = 60\n").expect("written");
    s.app
        .runtime
        .state_mut()
        .reload_config()
        .expect("the configuration is reloaded");
    s.iterate(None);
    s.until_no_flip_pending("the reload is carried out");
    assert!(!s.app.head_on(DP2));
    s.app.kms.refuse_prepared_chains(DP4.0);
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .keep_value(dp2::CONNECTOR, dp2::COLORSPACE, 0);
    let change = s.heads_change(&[
        (DP2, enabled(in_mode(mode(600, 360, 30_000)))),
        (DP4, enabled(in_mode(mode(640, 480, 60_000)))),
    ]);

    let (outcome, log) = capture(|| s.app.change_heads(&change));
    s.until_no_flip_pending("the put-back's frames are flipped");

    assert!(
        matches!(
            &outcome,
            HeadsChangeOutcome::RollbackFailed {
                cause: HeadsChangeFailure::Head { head: DP4, .. },
                off,
            } if off.is_empty()
        ),
        "{outcome:?}"
    );
    assert_eq!(
        one_line(&log, "the heads change could not be rolled back").level,
        Level::ERROR
    );
    assert!(!s.app.head_on(DP2), "DP-2 is off as it was");
    assert_eq!(s.refresh_of(DP2), 143_998, "the mode from before");
    let shown = *s.app.shown.get(DP2).expect("shown");
    assert_eq!((shown.power, shown.color), (Power::Off, DesiredColor::Sdr));
    assert_eq!(s.app.desired, s.app.shown, "HDR is no longer wanted");
    assert_eq!(
        s.app.wanted(&s.app.wishes, &s.app.shown),
        s.app.desired,
        "the wishes keep SDR and the power off"
    );
    s.end();
}

/// The change asked of DP-2 in HDR at 60 Hz: its 30 Hz at (0, 40), and DP-4 at (600, 40).
fn dp2_at_30_hz_lower(s: &Session) -> HeadsChange {
    s.heads_change(&[
        (
            DP2,
            enabled(HeadSettings {
                position: Some(Point::new(0, 40)),
                ..in_mode(mode(600, 360, 30_000))
            }),
        ),
        (DP4, enabled(at(600, 40))),
    ])
}

/// m6-plan 2.1 の 4 "色の当て直しの失敗", P-03 and P2-01: DP-2, in HDR, is made anew in its
/// 30 Hz and KMS refuses its HDR then (another master left its connector SDR, and KMS
/// refuses the TEST of the HDR written over it, once). The modes were
/// applied, so the change puts every head back from what was applied: DP-2 at 60 Hz in HDR
/// where it was, DP-4 where it was. The adoption of DP-2 in the change read the candidate
/// (lower), that of the put-back the wishes from before (where it was).
#[test]
fn a_color_refused_after_the_modeset_rolls_back_from_what_was_applied() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(HDR_DESK);
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    let before = s.outputs_state();
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .set_value(dp2::CONNECTOR, dp2::COLORSPACE, 0);
    color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    let change = dp2_at_30_hz_lower(&s);

    let (outcome, log) = capture(|| s.app.change_heads(&change));
    s.until_no_flip_pending("the put-back's first frames are flipped");

    assert!(
        matches!(
            &outcome,
            HeadsChangeOutcome::RolledBack(HeadsChangeFailure::Step {
                head: DP2,
                step: Step::Color(DesiredColor::Hdr(_)),
                ..
            })
        ),
        "{outcome:?}"
    );
    assert_eq!(
        adoptions(&log, "DP-2"),
        [
            ("0".to_owned(), "40".to_owned()),
            ("0".to_owned(), "0".to_owned())
        ],
        "the change read the candidate, the put-back the wishes before"
    );
    assert_eq!(s.outputs_state(), before);
    assert_eq!(s.refresh_of(DP2), 60_000);
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    assert_eq!((s.shown_at(DP4).0, s.shown_at(DP4).1), (600, 0));

    s.app.reload_outputs();
    assert_eq!(
        s.refresh_of(DP2),
        60_000,
        "the candidate is not brought back"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// CP-M6-2 E1-2: DP-2, in HDR, is made anew in its 30 Hz and KMS refuses its HDR then, while
/// DP-4 only moves; in the put-back KMS refuses DP-2's chain in its 60 Hz too, so the
/// configuration drives DP-2 again in the 30 Hz the change applied, and the put-back fails.
/// Every head's output is where the app shows the head (DP-4 moved too): what the app shows,
/// the state's output frames and the frames drawn agree.
#[test]
fn a_put_back_that_fails_lays_the_outputs_out_where_the_heads_are_shown() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(HDR_DESK);
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .set_value(dp2::CONNECTOR, dp2::COLORSPACE, 0);
    color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    s.app
        .kms
        .refuse_chains_in(DP2.0, mode_facts(600, 360, 60_000, true));
    let change = dp2_at_30_hz_lower(&s);

    let outcome = s.app.change_heads(&change);
    s.until_no_flip_pending("the frames are flipped");

    assert!(
        matches!(
            &outcome,
            HeadsChangeOutcome::RollbackFailed {
                cause: HeadsChangeFailure::Step { head: DP2, .. },
                off,
            } if off.is_empty()
        ),
        "{outcome:?}"
    );
    assert_eq!(
        s.refresh_of(DP2),
        30_000,
        "driven again as the change applied"
    );
    for head in [DP2, DP4] {
        let shown = s
            .app
            .shown
            .get(head)
            .expect("shown")
            .frame()
            .expect("a frame");
        let h = s.app.heads.get(head).expect("driven");
        let state = s.app.runtime.state().output_frame(h.id).expect("an output");
        assert_eq!((state, *h.output.frame()), (shown, shown), "{head:?}");
    }
    assert_eq!((s.shown_at(DP4).0, s.shown_at(DP4).1), (600, 40));
    s.end();
}

/// m6-plan 4.13 "戻しの中の断り" (P-03): the driver keeps DP-2's connector SDR, so KMS
/// takes no HDR of it, neither in the change's 30 Hz nor in the put-back's 60 Hz: the
/// put-back fails, an ERROR tells it, and HDR, which DP-2 could not be shown in, is no longer
/// wanted (as `unwish_refused` drops a refused color); the app wants what it shows.
#[test]
fn a_put_back_whose_color_is_refused_too_fails_and_drops_that_color() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(HDR_DESK);
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .keep_value(dp2::CONNECTOR, dp2::COLORSPACE, 0);
    let change = dp2_at_30_hz_lower(&s);

    let (outcome, log) = capture(|| s.app.change_heads(&change));
    s.until_no_flip_pending("the put-back's first frames are flipped");

    assert!(
        matches!(
            &outcome,
            HeadsChangeOutcome::RollbackFailed {
                cause: HeadsChangeFailure::Step { head: DP2, .. },
                ..
            }
        ),
        "{outcome:?}"
    );
    let failed = one_line(&log, "the heads change could not be rolled back");
    assert_eq!(failed.level, Level::ERROR);
    assert_eq!(s.refresh_of(DP2), 60_000, "the mode from before");
    assert_eq!(
        s.app.desired.get(DP2).expect("wanted").color,
        DesiredColor::Sdr,
        "HDR is no longer wanted"
    );
    assert_eq!(s.app.desired, s.app.shown);
    s.end();
}

/// m6-plan 4.13 "色" (PR-07): DP-2, in HDR, is made anew in its 30 Hz: applied, and it shows
/// HDR in it; the app still wants HDR of it, and its wishes set no color.
#[test]
fn an_hdr_head_keeps_its_color_across_a_change_of_its_mode() {
    let _slot = GpuSlot::acquire();
    let (mut s, dir) = on(HDR_DESK);
    let color = s.app.desired.get(DP2).expect("wanted").color;
    let change = dp2_at_30_hz_lower(&s);

    let outcome = s.app.change_heads(&change);
    s.until_no_flip_pending("the new mode's first frame is flipped");

    assert!(
        matches!(outcome, HeadsChangeOutcome::Applied),
        "{outcome:?}"
    );
    assert_eq!(s.refresh_of(DP2), 30_000);
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    assert!(matches!(color, DesiredColor::Hdr(_)));
    assert_eq!(
        s.app.desired.get(DP2).expect("wanted").color,
        color,
        "the color wanted of DP-2 and its overrides are as they were"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        HDR_DESK
    );
    s.end();
}

/// m6-s11 2's s11-outputs (WS): an applied change tells each head as it left it, once it is
/// applied (one line a head, with the heads' count): DP-2 in its 30 Hz, shown in HDR and still
/// wanted in HDR as before the change, its VRR as applied (none); DP-4 as it was; HDMI-A-2
/// off. A refused change tells no head.
#[test]
fn an_applied_change_tells_each_head_its_vrr_and_color() {
    const TOLD: &str = "a head as the heads change left it";
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(HDR_DESK);
    let change = dp2_at_30_hz_lower(&s);

    let (outcome, log) = capture(|| s.app.change_heads(&change));

    assert!(
        matches!(outcome, HeadsChangeOutcome::Applied),
        "{outcome:?}"
    );
    let told: Vec<Vec<Option<&str>>> = log
        .lines(TOLD)
        .iter()
        .map(|line| {
            assert_eq!(line.level, Level::INFO);
            [
                "connector",
                "heads",
                "enabled",
                "mode",
                "scale",
                "vrr",
                "color",
                "wish",
                "wish_before",
            ]
            .iter()
            .map(|key| line.field(key))
            .collect()
        })
        .collect();
    let row = |connector, enabled, mode, color| {
        let scale = if enabled == "true" { "1" } else { "-" };
        vec![
            Some(connector),
            Some("3"),
            Some(enabled),
            Some(mode),
            Some(scale),
            Some("off"),
            Some(color),
            Some(color),
            Some(color),
        ]
    };
    assert_eq!(
        told,
        [
            row("HDMI-A-2", "false", "-", "sdr"),
            row("DP-2", "true", "600x360@30000", "hdr"),
            row("DP-4", "true", "320x240@60000", "sdr"),
        ]
    );
    s.until_no_flip_pending("the new mode's first frame is flipped");
    let refused = s.heads_change(&[(DP2, enabled(in_mode(mode(600, 360, 143_998))))]);
    let (outcome, log) = capture(|| s.app.change_heads(&refused));
    assert!(
        matches!(outcome, HeadsChangeOutcome::Refused(_)),
        "{outcome:?}"
    );
    assert!(log.lines(TOLD).is_empty(), "a refusal tells no head");
    s.end();
}

/// m6-s11 2's s11-outputs (the audit before S11): the line of each head tells the VRR
/// applied to it, not a constant: DP-2, able to run at a variable refresh and asked to always,
/// runs at it when DP-4 moves (no modeset of DP-2) and is told `vrr=on`; DP-4 and HDMI-A-2,
/// at no variable refresh, `vrr=off`.
#[test]
fn an_applied_change_tells_the_vrr_applied_to_each_head() {
    use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeSource};
    use crate::output::vrr::VrrMode;
    const TOLD: &str = "a head as the heads change left it";
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("outputs.toml"), DESK).expect("written");
    let path = dir.path().to_str().expect("a UTF-8 path");
    let mut facts = heads();
    facts[1] = facts[1].clone().with_vrr_capable(Some(true));
    facts[1].vrr_range = Ok(Some(VrrRange {
        min_hz: 48,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    }));
    let mut s = Session::start_heads(&["--config-dir", path], LIMITS, facts);
    s.until_no_flip_pending("the first frames are flipped");
    s.app
        .change_output(&super::vrr::vrr_mode(VrrMode::Always))
        .expect("VRR wanted");
    s.until_app("a flip applies DP-2's VRR", |s| {
        let dp2 = s.app.heads.get_mut(DP2).expect("DP-2");
        dp2.output.presenter_mut().vrr().applied == Some(true)
    });
    s.until_no_flip_pending("DP-2's VRR flip is done");
    let change = s.heads_change(&[(DP4, enabled(at(600, 40)))]);

    let (outcome, log) = capture(|| s.app.change_heads(&change));

    assert!(
        matches!(outcome, HeadsChangeOutcome::Applied),
        "{outcome:?}"
    );
    let told: Vec<(Option<&str>, Option<&str>)> = log
        .lines(TOLD)
        .iter()
        .map(|line| (line.field("connector"), line.field("vrr")))
        .collect();
    assert_eq!(
        told,
        [
            (Some("HDMI-A-2"), Some("off")),
            (Some("DP-2"), Some("on")),
            (Some("DP-4"), Some("off")),
        ]
    );
    // DP-2's line, as S11's report reads it.
    crate::testkit::pinned_log::assert_pinned(log.lines(TOLD)[1], &[]);
    s.end();
}

/// ADR-030 decision 16 (the mode written where it acts): DP-2, in HDR, asked at 143.998 Hz,
/// above the rules' HDR refresh, which the app would lower to 60 Hz: refused, nothing
/// changes.
#[test]
fn an_hdr_mode_above_the_rules_is_refused() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(HDR_DESK);
    let before = s.outputs_state();
    let change = s.heads_change(&[(DP2, enabled(in_mode(mode(600, 360, 143_998))))]);
    s.journal.take();

    let outcome = s.app.change_heads(&change);

    assert!(
        matches!(
            outcome,
            HeadsChangeOutcome::Refused(HeadsChangeRefusal::Rules(PlanError::HdrRefresh {
                head: DP2,
                ..
            }))
        ),
        "{outcome:?}"
    );
    assert!(kms_changes(&s.journal.take()).is_empty());
    assert_eq!(s.outputs_state(), before);
    s.end();
}

/// m6-plan 3.22: a change that turns every head off, one that leaves a head out or names a
/// monitor that is not connected, VRR asked of a head without it, and any change while the
/// session is paused are refused, with nothing touched.
#[test]
fn changes_the_gates_refuse_touch_nothing() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let before = s.outputs_state();
    s.journal.take();

    let all_off = s.heads_change(&[(DP2, HeadWanted::Disabled), (DP4, HeadWanted::Disabled)]);
    let mut left_out = s.heads_change(&[]);
    left_out
        .heads
        .retain(|(identity, _)| identity.connector != "DP-4");
    let mut unknown = s.heads_change(&[]);
    unknown.heads[0].0.serial = "elsewhere".into();
    let vrr = s.heads_change(&[(
        DP4,
        enabled(HeadSettings {
            adaptive_sync: Some(true),
            ..HeadSettings::default()
        }),
    )]);

    for (change, what) in [
        (&all_off, "all off"),
        (&left_out, "left out"),
        (&unknown, "unknown"),
        (&vrr, "vrr"),
    ] {
        let outcome = s.app.change_heads(change);
        let tested = s.app.test_heads(change);
        match what {
            "all off" => assert!(
                matches!(
                    outcome,
                    HeadsChangeOutcome::Refused(HeadsChangeRefusal::AllOff)
                ) && matches!(tested, Err(HeadsChangeRefusal::AllOff)),
                "{outcome:?} {tested:?}"
            ),
            "vrr" => assert!(
                matches!(
                    outcome,
                    HeadsChangeOutcome::Refused(HeadsChangeRefusal::Setting { head: DP4 })
                ) && matches!(tested, Err(HeadsChangeRefusal::Setting { head: DP4 })),
                "{outcome:?} {tested:?}"
            ),
            _ => assert!(
                matches!(
                    outcome,
                    HeadsChangeOutcome::Refused(HeadsChangeRefusal::Heads)
                ) && matches!(tested, Err(HeadsChangeRefusal::Heads)),
                "{what}: {outcome:?} {tested:?}"
            ),
        }
    }
    let entries = s.journal.take();
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, TtyEntry::TestConfiguration { .. })),
        "{entries:?}"
    );
    assert!(kms_changes(&entries).is_empty(), "{entries:?}");
    assert_eq!(s.outputs_state(), before);

    s.pause();
    let moved = s.heads_change(&[(DP4, enabled(at(600, 10)))]);
    assert!(matches!(
        s.app.change_heads(&moved),
        HeadsChangeOutcome::Refused(HeadsChangeRefusal::Paused)
    ));
    assert!(matches!(
        s.app.test_heads(&moved),
        Err(HeadsChangeRefusal::Paused)
    ));
    assert_eq!(s.outputs_state(), before);
    s.activate();
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m6-plan 3.19 (P-01): a `test` TESTs the change once on the whole device and applies
/// nothing: no modeset, no chain, no power, color or wish changes, no preparation kept; a
/// change KMS refuses is the TEST's refusal.
#[test]
fn a_test_tests_once_and_changes_nothing() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let before = s.outputs_state();
    let driven = s.driven();
    let change = s.heads_change(&[
        (DP4, enabled(in_mode(mode(640, 480, 60_000)))),
        (DP2, enabled(at(0, 100))),
    ]);
    s.journal.take();

    let tested = s.app.test_heads(&change);

    tested.expect("KMS takes it");
    let entries = s.journal.take();
    let tests = entries
        .iter()
        .filter(|e| matches!(e, TtyEntry::TestConfiguration { refused: None }))
        .count();
    assert_eq!(tests, 1, "{entries:?}");
    assert!(kms_changes(&entries).is_empty(), "{entries:?}");
    assert_eq!(s.outputs_state(), before);
    assert_eq!(s.driven(), driven);
    assert_eq!(s.app.kms.live_preparations(), 0);

    s.app.kms.refuse_configurations(ConfigRefusal::Mode {
        connector: DP4.0,
        mode: mode_facts(640, 480, 60_000, false),
    });
    let refused = s.app.test_heads(&change);
    assert!(
        matches!(refused, Err(HeadsChangeRefusal::Test(_))),
        "{refused:?}"
    );
    assert_eq!(s.outputs_state(), before);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m6-plan 3.21 (b): the device's configuration generation went on (a hotplug within the
/// debounce, a color switch) while the heads' serial stayed: the change is prepared anew in
/// the generation as it is, and applies.
#[test]
fn a_change_after_the_generation_went_on_is_prepared_anew() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let change = s.heads_change(&[(DP4, enabled(in_mode(mode(640, 480, 60_000))))]);
    let generation = s.app.kms_order.generation();
    s.app.kms_order.hotplugged();
    assert_ne!(s.app.kms_order.generation(), generation);

    let outcome = s.app.change_heads(&change);

    assert!(
        matches!(outcome, HeadsChangeOutcome::Applied),
        "{outcome:?}"
    );
    assert_eq!(s.shown_at(DP4).2, mode(640, 480, 60_000));
    s.until_no_flip_pending("the new mode's first frame is flipped");
    s.end();
}

/// The 99th percentile of `samples`.
fn p99(mut samples: Vec<Duration>) -> Duration {
    samples.sort_unstable();
    let n = samples.len();
    samples[(n * 99).div_ceil(100) - 1]
}

/// m6-plan 5 章の W7 (CP-M6-0 P2-22): the synchronous configuration turn holds the loop, and
/// the input with it, for as long as it takes; each turn tells how long, and the change tells
/// how long it held the loop in all (its TEST, its turns, its color and power steps, a
/// put-back), at least as long as its turn. On the fake device (no modeset of a real
/// monitor) twenty changes of DP-4's mode stay far below the 250 ms that would ask for the
/// asynchronous turn; S11 measures the real ones from the same lines.
#[test]
fn each_configuration_turn_tells_how_long_it_held_the_loop() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let modes = [mode(640, 480, 60_000), mode(320, 240, 60_000)];

    let mut held = Vec::new();
    for n in 0..20 {
        let change = s.heads_change(&[(DP4, enabled(in_mode(modes[n % 2])))]);
        let (outcome, log) = capture(|| s.app.change_heads(&change));
        assert!(
            matches!(outcome, HeadsChangeOutcome::Applied),
            "{outcome:?}"
        );
        let line = one_line(&log, "the configuration turn held the loop");
        assert_eq!(line.level, Level::INFO);
        let us: u64 = line
            .field("held_us")
            .and_then(|v| v.parse().ok())
            .expect("held_us");
        // The whole change holds the loop at least as long: its TEST, its turn, its steps.
        let changed = one_line(&log, "the heads changed");
        let whole: u64 = changed
            .field("held_us")
            .and_then(|v| v.parse().ok())
            .expect("the change's held_us");
        assert!(whole >= us, "{whole} < {us}");
        held.push(Duration::from_micros(whole));
        s.until_no_flip_pending("the new mode's first frame is flipped");
    }

    let p99 = p99(held);
    eprintln!("the heads change's p99 on the fake device: {p99:?}");
    assert!(p99 < Duration::from_millis(250), "{p99:?}");
    s.end();
}

/// Every submission slot of the GPU is in flight as DP-4's mode changes, by an
/// output-management client or by kokectl: neither the new mode's first frame nor the old one's
/// can be drawn, which leaves DP-4 dark. Nobody asks for it again: a later try lights it as it
/// was once the GPU has room.
#[test]
fn a_head_left_dark_by_a_mode_change_on_a_busy_gpu_is_lit_again_as_it_was() {
    let _slot = GpuSlot::acquire();
    let (mut s, _dir) = on(DESK);
    let gpu = s.app.runtime.renderer_mut().gpu().clone();
    let before = s.app.shown.clone();

    for by_client in [true, false] {
        // While a submission is recorded, the device refuses another one.
        let recorded = gpu.begin_submission().expect("a submission");
        if by_client {
            let change = s.heads_change(&[(DP4, enabled(in_mode(mode(640, 480, 60_000))))]);
            let outcome = s.app.change_heads(&change);
            assert!(
                matches!(&outcome, HeadsChangeOutcome::RollbackFailed {
                    cause: HeadsChangeFailure::NotYet { head: DP4, .. },
                    off,
                } if *off == [DP4]),
                "{outcome:?}"
            );
        } else {
            let mode = ModeSpec {
                width: 640,
                height: 480,
                refresh_mhz: None,
            };
            let change = OutputChange {
                output: "DP-4".into(),
                settings: OutputSettings {
                    mode: Some(mode),
                    ..OutputSettings::default()
                },
                save: false,
            };
            let refused = s.app.change_output(&change).expect_err("a busy GPU");
            assert!(refused.to_string().contains("busy"), "{refused}");
        }
        assert!(!s.driven().contains_key(&DP4), "DP-4 is dark");
        s.run_for(Duration::from_millis(1_200));
        assert!(!s.driven().contains_key(&DP4), "the GPU is still busy");
        drop(recorded);

        s.until_app("DP-4 is lit", |s| s.driven().contains_key(&DP4));
        assert_eq!(s.app.shown, before, "by a client: {by_client}");
        assert!(!s.app.fd_retry_timer.is_armed());
        assert!(!s.app.stop.is_stopping(), "{:?}", s.app.stop.reason());
        s.until_no_flip_pending("the frames are flipped");
    }
    drop(gpu);
    s.end();
}

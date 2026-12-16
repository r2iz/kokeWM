// SPDX-License-Identifier: GPL-3.0-or-later
//! m5a-plan X2 (3 の 22) L3: the TTY mode TESTs each configuration of its heads on the
//! whole (fake) KMS device before any head is turned off. A change KMS refuses is answered
//! with the refusal and changes nothing; at the start a refused TEST is a WARN, and the
//! heads KMS takes light one at a time; `kokectl output test` TESTs without applying, and
//! refuses, as the change would, HDR asked of a head that cannot show it. A change whose
//! put-back KMS refuses too names the heads it left off (m5a-tables F-rollback).

use koke_gpu::testing::GpuSlot;
use smithay::backend::allocator::Fourcc;
use tracing::Level;

use super::heads::{desk, small};
use super::{LIMITS, Session, config, one_line, parts_on};
use crate::app::control::ControlError;
use crate::app::output_change::{OutputChange, OutputChangeError, RefusedOutputStep};
use crate::app::output_config::{ConfigureOutputsError, Step};
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::tty::outputs::{HeadFacts, ScanoutModifiers};
use crate::output::configure::{ConfigureError, DesiredColor, HeadId};
use crate::testkit::fake_tty::{ConfigRefusal, dp4_connector, mode_facts};
use crate::testkit::log_capture::capture;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

const HDMI: HeadId = HeadId(548);
const DP2: HeadId = HeadId(521);
const DP4: HeadId = HeadId(535);

/// The journal's modesets and chains made or let go (the TESTs and the frames left out).
fn changes(entries: &[TtyEntry]) -> Vec<&TtyEntry> {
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

/// This machine's three heads, DP-4 also offering 640x480.
fn desk_with_a_second_dp4_mode() -> Vec<HeadFacts> {
    let mut heads = desk();
    heads[2]
        .connector
        .modes
        .push(mode_facts(640, 480, 60_000, false));
    heads
}

/// DP-4 in 640x480, as kokectl asks it (`outputs.toml` names modes so).
fn dp4_at_640x480() -> OutputChange {
    OutputChange {
        output: "DP-4".into(),
        settings: OutputSettings {
            mode: Some(ModeSpec {
                width: 640,
                height: 480,
                refresh_mhz: None,
            }),
            ..OutputSettings::default()
        },
        save: false,
    }
}

/// m5a-plan X2 "起動で断られても点けられる head は点く": KMS refuses the start's three heads
/// as a whole (a WARN), and DP-4 at its own chain on the way one at a time; DP-2 and
/// HDMI-A-2, which KMS takes together, light, through a TEST that passes.
#[test]
fn a_start_kms_refuses_lights_the_heads_it_can() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&[]);
    let journal = TtyJournal::new();
    let (mut parts, validation) = parts_on(&cfg, LIMITS, &journal, DeviceState::new(), desk());
    parts
        .kms
        .refuse_configurations(ConfigRefusal::LitCrtcs { max: 2 });
    for modifiers in [ScanoutModifiers::Explicit, ScanoutModifiers::Implicit] {
        parts.kms.refuse_chains(DP4.0, modifiers);
    }

    let (mut s, log) = capture(|| Session::from_parts(&cfg, parts, journal, validation));

    assert_eq!(
        s.driven().keys().copied().collect::<Vec<_>>(),
        [DP2, HDMI],
        "the heads KMS takes"
    );
    let warned = one_line(
        &log,
        "KMS refused the configuration's TEST; driving the heads one at a time",
    );
    assert_eq!(warned.level, Level::WARN);
    let tests: Vec<_> = log
        .lines("config test")
        .iter()
        .map(|line| line.field("result").unwrap_or_default().to_owned())
        .collect();
    assert!(
        tests.first().is_some_and(|r| r.starts_with("refused"))
            && tests.last().is_some_and(|r| r == "ok"),
        "{tests:?}"
    );
    s.until_no_flip_pending("the first frames are flipped");
    s.end();
}

/// m5a-plan X2 "断られた構成で modeset 0 と前の構成のまま": kokectl asks DP-4 in a mode KMS
/// refuses together with the other heads; the answer is the refusal, no head is turned off,
/// no chain is made, and the app wants and shows what it did.
#[test]
fn a_change_kms_refuses_changes_nothing() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, desk_with_a_second_dp4_mode());
    s.until_no_flip_pending("the first frames are flipped");
    let (driven, desired, shown) = (s.driven(), s.app.desired.clone(), s.app.shown.clone());
    s.app.kms.refuse_configurations(ConfigRefusal::Mode {
        connector: DP4.0,
        mode: mode_facts(640, 480, 60_000, false),
    });
    s.journal.take();

    let refused = s.app.change_output(&dp4_at_640x480());

    assert!(
        matches!(
            &refused,
            Err(OutputChangeError::Refused(ConfigureOutputsError::Modes(
                ControlError::Configure(ConfigureError::TestRefused { .. })
            )))
        ),
        "{refused:?}"
    );
    let entries = s.journal.take();
    assert!(changes(&entries).is_empty(), "{entries:?}");
    assert!(
        entries.contains(&TtyEntry::TestConfiguration {
            refused: Some(rustix::io::Errno::INVAL)
        }),
        "{entries:?}"
    );
    assert_eq!(s.driven(), driven);
    assert_eq!(s.app.desired, desired);
    assert_eq!(s.app.shown, shown);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// m5a-plan X2 "`kokectl output test` の答え": the configuration the app wants, every head
/// lit anew, is TESTed and passes with nothing applied; with DP-4 in a mode KMS refuses it
/// is the TEST's refusal; a head no one has is not found.
#[test]
fn output_test_tests_without_applying() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, desk_with_a_second_dp4_mode());
    s.until_no_flip_pending("the first frames are flipped");
    let driven = s.driven();
    s.journal.take();

    let (passed, log) = capture(|| s.app.test_outputs(&[]));
    s.app.kms.refuse_configurations(ConfigRefusal::Mode {
        connector: DP4.0,
        mode: mode_facts(640, 480, 60_000, false),
    });
    let refused = s.app.test_outputs(&[dp4_at_640x480()]);
    let unknown = s.app.test_outputs(&[OutputChange {
        output: "DP-9".into(),
        ..dp4_at_640x480()
    }]);

    let passed = passed.expect("KMS takes the heads as they are");
    let names: Vec<&str> = passed.outputs.iter().map(|o| o.output.as_str()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    for name in ["DP-2", "DP-4", "HDMI-A-2"] {
        assert!(names.contains(&name), "{names:?}");
    }
    let dp4 = passed
        .outputs
        .iter()
        .find(|o| o.output == "DP-4")
        .expect("DP-4");
    assert_eq!(dp4.mode.size.w(), 320, "its mode now");
    let tested = one_line(&log, "config test");
    assert_eq!(tested.field("result"), Some("ok"));
    assert_eq!(tested.field("lit"), Some("3"));
    assert!(
        matches!(
            &refused,
            Err(OutputChangeError::Refused(ConfigureOutputsError::Modes(
                ControlError::Configure(ConfigureError::TestRefused { .. })
            )))
        ),
        "{refused:?}"
    );
    assert!(
        matches!(&unknown, Err(OutputChangeError::UnknownOutput(name)) if name == "DP-9"),
        "{unknown:?}"
    );
    let entries = s.journal.take();
    assert!(changes(&entries).is_empty(), "{entries:?}");
    assert_eq!(s.driven(), driven);
    assert_eq!(s.app.kms.live_preparations(), 0);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// While another VT is shown, nothing is TESTed: `output test` answers that the session is
/// paused.
#[test]
fn output_test_waits_for_the_session() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(
        &[],
        LIMITS,
        vec![HeadFacts::read(small(dp4_connector(), 320, 240), None)],
    );
    s.until_no_flip_pending("the first frame is flipped");
    s.pause();

    let paused = s.app.test_outputs(&[]);

    assert!(
        matches!(paused, Err(OutputChangeError::Paused)),
        "{paused:?}"
    );
    s.activate();
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// `output test` TESTs what a change would configure: a head KMS refused at the start, which
/// the app still wants and a change keeps off (`refused_kept_off`), is not lit by the TEST
/// either, so that the TEST does not refuse what the change would apply.
#[test]
fn output_test_keeps_off_the_heads_a_change_keeps_off() {
    let _slot = GpuSlot::acquire();
    let cfg = config(&[]);
    let journal = TtyJournal::new();
    let (mut parts, validation) = parts_on(&cfg, LIMITS, &journal, DeviceState::new(), desk());
    parts
        .kms
        .refuse_configurations(ConfigRefusal::LitCrtcs { max: 2 });
    for modifiers in [ScanoutModifiers::Explicit, ScanoutModifiers::Implicit] {
        parts.kms.refuse_chains(DP4.0, modifiers);
    }
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");

    let tested = s.app.test_outputs(&[]);

    let tested = tested.expect("KMS takes the heads a change would light");
    let mut names: Vec<&str> = tested.outputs.iter().map(|o| o.output.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, ["DP-2", "HDMI-A-2"]);
    s.end();
}

/// m5a-tables 5.3 (2) "戻しの失敗" in the TTY loop (F-rollback; J-2187): KMS takes the
/// configuration's TEST, then refuses DP-4's chain in its new mode and its put-back in the
/// mode before as well. The change is answered as a put-back refused, naming DP-4 left off
/// (what kokectl's answer tells as `failed`, "could not be turned on again": `ipc::answer`'s
/// `a_change_the_backend_does_not_make_says_why`), an ERROR tells it, the other heads are
/// as they were, and DP-4 is shown off, so that the next configuration asks for it again.
#[test]
fn a_change_whose_put_back_kms_refuses_names_the_head_left_off() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, desk_with_a_second_dp4_mode());
    s.until_no_flip_pending("the first frames are flipped");
    let driven = s.driven();
    s.app.kms.refuse_prepared_chains(DP4.0);
    for modifiers in [ScanoutModifiers::Explicit, ScanoutModifiers::Implicit] {
        s.app.kms.refuse_chains(DP4.0, modifiers);
    }

    let (refused, log) = capture(|| s.app.change_output(&dp4_at_640x480()));

    match &refused {
        Err(OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Configure(
            ConfigureError::RollbackFailed { head, off, .. },
        )))) => {
            assert_eq!(*head, DP4);
            assert_eq!(*off, [DP4]);
        }
        other => panic!("{other:?}"),
    }
    let left_off = one_line(&log, "the head cannot be driven again as it was; it is off");
    assert_eq!(left_off.level, Level::ERROR);
    let mut kept = driven;
    kept.remove(&DP4);
    assert_eq!(s.driven(), kept, "the other heads as they were");
    assert!(
        s.app.shown.get(DP4).is_some_and(|o| !o.enabled),
        "DP-4 is shown off"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// `output` switched to HDR, as `kokectl output test NAME=hdr` asks it.
fn hdr_on(output: &str) -> OutputChange {
    OutputChange {
        output: output.into(),
        settings: OutputSettings {
            hdr: Some(true),
            ..OutputSettings::default()
        },
        save: false,
    }
}

/// cp-m5a-4 G2-2 (J-2162: `output test` answers whether the change applies): HDR asked of
/// HDMI-A-2, whose sink shows no HDR, is refused as the change's color step is, before any
/// buffer is prepared or anything TESTed, and the app wants and shows what it did; the
/// change itself is refused that step.
#[test]
fn output_test_refuses_hdr_a_head_cannot_show() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, desk_with_a_second_dp4_mode());
    s.until_no_flip_pending("the first frames are flipped");
    let (driven, desired, shown) = (s.driven(), s.app.desired.clone(), s.app.shown.clone());
    let wishes = format!("{:?}", s.app.wishes);
    s.journal.take();

    let (refused, log) = capture(|| s.app.test_outputs(&[hdr_on("HDMI-A-2")]));

    match &refused {
        Err(OutputChangeError::Refused(ConfigureOutputsError::Modes(ControlError::Refused(
            why,
        )))) => assert!(why.to_string().starts_with("HDMI-A-2's HDR"), "{why}"),
        other => panic!("{other:?}"),
    }
    let entries = s.journal.take();
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, TtyEntry::TestConfiguration { .. })),
        "nothing TESTed: {entries:?}"
    );
    assert!(changes(&entries).is_empty(), "{entries:?}");
    assert!(log.lines("config test").is_empty(), "{log:?}");
    assert_eq!(s.app.kms.live_preparations(), 0);
    assert_eq!(s.driven(), driven);
    assert_eq!(s.app.desired, desired);
    assert_eq!(s.app.shown, shown);
    assert_eq!(format!("{:?}", s.app.wishes), wishes);

    let changed = s.app.change_output(&hdr_on("HDMI-A-2"));

    match &changed {
        Err(OutputChangeError::StepsRefused(steps)) => assert!(
            matches!(
                steps.as_slice(),
                [RefusedOutputStep {
                    output,
                    step: Step::Color(DesiredColor::Hdr(_)),
                    ..
                }] if output == "HDMI-A-2"
            ),
            "{steps:?}"
        ),
        other => panic!("{other:?}"),
    }
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// cp-m5a-4 G2-2: HDR asked of DP-2, whose sink shows it, is TESTed with its 10-bit
/// buffers and passes.
#[test]
fn output_test_tests_hdr_a_head_can_show() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, desk_with_a_second_dp4_mode());
    s.until_no_flip_pending("the first frames are flipped");

    let tested = s.app.test_outputs(&[hdr_on("DP-2")]);

    let tested = tested.expect("KMS takes DP-2 in HDR");
    let dp2 = tested
        .outputs
        .iter()
        .find(|o| o.output == "DP-2")
        .expect("DP-2");
    assert!(dp2.hdr);
    assert!(
        [
            Fourcc::Xrgb2101010,
            Fourcc::Argb2101010,
            Fourcc::Xbgr2101010,
            Fourcc::Abgr2101010
        ]
        .contains(&dp2.format.code),
        "{:?}",
        dp2.format
    );
    assert!(
        tested
            .outputs
            .iter()
            .filter(|o| o.output != "DP-2")
            .all(|o| !o.hdr),
        "{tested:?}"
    );
    assert_eq!(s.app.kms.live_preparations(), 0);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

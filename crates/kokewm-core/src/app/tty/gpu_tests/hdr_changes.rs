// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 O8: HDR from kokectl on the TTY (this machine's heads on the fake KMS device, small
//! modes, DP-2 with its masked EDID): `output DP-2 hdr on --save` switches DP-2 to HDR10
//! through what the app wants of it and keeps it in `outputs.toml`, so that the next start
//! comes up in HDR; the rules refuse HDR above `hdr_max_refresh_hz` (60 Hz unless
//! `config.toml` raises it) with their reason where the head has no mode of the size they
//! allow (m5b-plan H1a takes one where it has: [`plans`]); a color KMS refuses after a mode
//! change the change asked for leaves the new mode in SDR with the reason; a switch that
//! rolls back can be asked for again; HDR asked of a head kokectl powered off is refused
//! with the reason (O5); and kokectl's `outputs` tells what each head shows.

use std::fs;
use std::path::Path;

use koke_color::OutputColor;
use koke_geom::Scale120;
use koke_gpu::testing::GpuSlot;
use koke_ipc::reply::{self, Outputs};
use koke_ipc::{ErrorCode, OutputSelector, Request, Response, Value};
use smithay::backend::allocator::Fourcc;
use smithay::reexports::rustix::io::Errno;

use super::heads::{desk, on_desk};
use super::{LIMITS, Session};
use crate::app::ipc::answer;
use crate::app::output_change::{OutputChange, OutputChangeError, RefusedOutputStep};
use crate::app::output_config::Step;
use crate::app::profiles::file::load;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::color::ConnectorColors as _;
use crate::backend::tty::color::writer::CommitMode;
use crate::output::configure::{DesiredColor, HeadId, Power};
use crate::output::drm::ScanoutDepth;
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_tty::mode_facts;
use crate::testkit::tty_journal::TtyEntry;

const DP2: HeadId = HeadId(521);

mod automatic;
mod plans;

/// `outputs.toml`: HDMI-A-2 off; DP-2 (by its EDID's make and model) at the origin with an
/// SDR white of 250 cd/m², in SDR; DP-4 to its right.
const SDR_DESK: &str = r#"[[output]]
match = { connector = "HDMI-A-2" }
enabled = false

[[output]]
match = { make = "IOC", model = "27M2V" }
position = [0, 0]
sdr_white = 250

[[output]]
match = { connector = "DP-4" }
position = [600, 0]
"#;

/// [`SDR_DESK`] with DP-2 at 143.998 Hz.
const FAST_DESK: &str = r#"[[output]]
match = { connector = "HDMI-A-2" }
enabled = false

[[output]]
match = { make = "IOC", model = "27M2V" }
mode = "600x360@143.998"
position = [0, 0]

[[output]]
match = { connector = "DP-4" }
position = [600, 0]
"#;

/// [`FAST_DESK`] with DP-2 in HDR, as `--save` keeps `hdr on` of it (no HDR mode: HDR is
/// asked in the 60 Hz the rules allow, m5b-plan H1a).
const FAST_HDR_DESK: &str = r#"[[output]]
match = { connector = "HDMI-A-2" }
enabled = false

[[output]]
match = { make = "IOC", model = "27M2V" }
mode = "600x360@143.998"
position = [0, 0]
hdr = true

[[output]]
match = { connector = "DP-4" }
position = [600, 0]
"#;

/// A configuration directory with `outputs` as its `outputs.toml`.
fn with_outputs(outputs: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    fs::write(dir.path().join("outputs.toml"), outputs).expect("written");
    dir
}

/// A session on this machine's heads with DP-2 offering 600x360 at 60 Hz (preferred) and at
/// 143.998 Hz, with the configuration directory `dir`.
fn on_fast_desk(dir: &Path) -> Session {
    let dir = dir.to_str().expect("a UTF-8 path");
    Session::start_heads(&["--config-dir", dir], LIMITS, fast_desk())
}

/// This machine's heads with DP-2 offering 600x360 at 60 Hz (preferred) and at 143.998 Hz.
fn fast_desk() -> Vec<HeadFacts> {
    let mut heads = desk();
    heads[1].connector.modes = vec![
        mode_facts(600, 360, 60_000, true),
        mode_facts(600, 360, 143_998, false),
    ];
    heads
}

/// A session on this machine's heads with DP-2 offering 600x360 at 143.998 Hz only (and
/// 320x240 at 60 Hz), with the configuration directory `dir`: HDR of 600x360 has no mode the
/// default rules allow (m5b-plan H1a picks none).
fn on_fast_only_desk(dir: &Path) -> Session {
    let mut heads = desk();
    heads[1].connector.modes = vec![
        mode_facts(600, 360, 143_998, true),
        mode_facts(320, 240, 60_000, false),
    ];
    let dir = dir.to_str().expect("a UTF-8 path");
    Session::start_heads(&["--config-dir", dir], LIMITS, heads)
}

/// kokectl's `output NAME hdr on|off [--save]`.
fn hdr_request(output: &str, on: bool, save: bool) -> Request {
    Request::OutputHdr {
        output: output.into(),
        on,
        sdr_white: None,
        peak: None,
        min: None,
        save,
    }
}

/// The code and the message of a failure.
fn refusal(response: Response) -> (ErrorCode, String) {
    match response {
        Response::Error { code, message } => (code, message),
        ok => panic!("{ok:?}"),
    }
}

impl Session {
    /// Whether `head` shows HDR10: its connector's colorspace, and the depth of its scanout
    /// buffers.
    pub(super) fn shows_hdr(&mut self, head: HeadId) -> (bool, ScanoutDepth) {
        let colorspace = self
            .app
            .kms
            .color_kms()
            .borrow()
            .value(head.0, dp2::COLORSPACE);
        let depth = self
            .app
            .heads
            .get_mut(head)
            .expect("the head")
            .output
            .presenter_mut()
            .depth();
        (colorspace == Some(dp2::BT2020_RGB), depth)
    }

    /// Iterates until `head`'s color switch is over and its frames are flipped.
    fn until_switched(&mut self, head: HeadId, what: &str) {
        self.until_app(what, |s| {
            let h = s.app.heads.get_mut(head).expect("the head");
            !h.hdr.held() && !h.output.presenter_mut().flip_pending()
        });
    }

    /// The refresh, in mHz, of the mode `head`'s output is shown in.
    pub(super) fn refresh_of(&self, head: HeadId) -> i32 {
        let h = self.app.heads.get(head).expect("the head");
        h.output.output().current_mode().expect("a mode").refresh
    }

    /// What kokectl's `outputs` tells of the output of connector `name`: whether it shows
    /// HDR, and its SDR white.
    fn told_hdr(&mut self, name: &str) -> (bool, Option<f64>) {
        let Response::Ok(payload) = answer(&mut self.app, Request::Outputs) else {
            panic!("kokectl outputs is answered");
        };
        let outputs: Outputs = reply::decode(payload).expect("the outputs");
        let output = outputs.outputs.iter().find(|o| o.name == name);
        let output = output.unwrap_or_else(|| panic!("no output {name}: {outputs:?}"));
        (output.hdr, output.sdr_white)
    }

    /// The SDR white `head`'s HDR driver wants, in cd/m², if it wants HDR10.
    fn sdr_white_of(&self, head: HeadId) -> Option<f64> {
        let h = self.app.heads.get(head).expect("the head");
        match h.hdr.desired().color() {
            OutputColor::Hdr10 {
                reference_white, ..
            } => Some(reference_white.get()),
            OutputColor::Sdr | OutputColor::SdrToneMapped { .. } => None,
        }
    }
}

/// m2-plan O8 (L2): kokectl's `output DP-2 hdr on --save` switches DP-2 to HDR10 (its
/// connector's color, its 10-bit buffers, the profile's SDR white) and keeps it in
/// `outputs.toml` with the profile's other settings; the session started again on the same
/// directory shows DP-2 in HDR from its start. `hdr off --save` brings it back to SDR and
/// keeps that.
#[test]
fn hdr_saved_from_kokectl_comes_back_after_a_restart() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(SDR_DESK);
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8), "SDR first");
    assert_eq!(s.told_hdr("DP-2"), (false, None), "kokectl outputs: SDR");

    let on = answer(&mut s.app, hdr_request("DP-2", true, true));
    s.until_switched(DP2, "the switch to HDR");

    assert_eq!(on, Response::Ok(Value::Null));
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    assert_eq!(s.sdr_white_of(DP2), Some(250.0), "the profile's SDR white");
    assert_eq!(
        s.told_hdr("DP-2"),
        (true, Some(250.0)),
        "kokectl outputs: HDR"
    );
    assert_eq!(s.told_hdr("DP-4"), (false, None));
    let saved = load(dir.path()).expect("readable").expect("a file");
    assert_eq!(saved.outputs.len(), 3, "{saved:?}");
    let dp2_profile = saved.outputs[1].settings;
    assert_eq!(dp2_profile.hdr, Some(true));
    assert_eq!(dp2_profile.sdr_white.map(|w| w.get()), Some(250.0));
    assert_eq!(
        saved.outputs[2].settings.hdr, None,
        "DP-4's profile as it was"
    );
    s.end();

    let mut s = on_desk(dir.path(), &[]);

    assert_eq!(
        s.shows_hdr(DP2),
        (true, ScanoutDepth::Bits10),
        "HDR from the start, before any switch could have flipped"
    );
    assert_eq!(s.sdr_white_of(DP2), Some(250.0));
    assert!(
        s.journal
            .entries()
            .iter()
            .any(|e| matches!(e, TtyEntry::ColorApply(state) if state.max_bpc == 10)),
        "DP-2's HDR state written at the start"
    );
    s.until_no_flip_pending("the first frames are flipped");

    let off = answer(&mut s.app, hdr_request("DP-2", false, true));
    s.until_switched(DP2, "the switch to SDR");

    assert_eq!(off, Response::Ok(Value::Null));
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    let saved = load(dir.path()).expect("readable").expect("a file");
    assert_eq!(saved.outputs[1].settings.hdr, Some(false));
    s.end();
}

/// m2-plan O5 with O8 (3.24, 3.26): HDR asked of a head kokectl powered off is refused with
/// the reason, nothing is written or saved, and what the app wants of DP-2 is what it shows
/// (off, SDR); powered on again, the same request switches it to HDR.
#[test]
fn hdr_of_a_powered_off_head_is_refused_with_the_reason() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(SDR_DESK);
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let power = |s: &mut Session, on| {
        let output = OutputSelector::Named("DP-2".into());
        answer(&mut s.app, Request::OutputPower { output, on })
    };
    assert_eq!(power(&mut s, false), Response::Ok(Value::Null));
    s.journal.take();

    let (code, message) = refusal(answer(&mut s.app, hdr_request("DP-2", true, true)));
    s.iterate(None);

    assert_eq!(code, ErrorCode::Refused, "{message}");
    for says in ["DP-2", "powered off"] {
        assert!(message.contains(says), "{says}: {message}");
    }
    assert!(
        !s.journal
            .take()
            .iter()
            .any(|e| matches!(e, TtyEntry::ColorApply(_))),
        "no color is written"
    );
    let wanted = s.app.desired.get(DP2).copied().expect("DP-2 is wanted");
    assert_eq!(
        (wanted.color, wanted.power),
        (DesiredColor::Sdr, Power::Off)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        SDR_DESK,
        "nothing is saved"
    );

    assert_eq!(power(&mut s, true), Response::Ok(Value::Null));
    s.until_switched(DP2, "DP-2 is on");
    let on = answer(&mut s.app, hdr_request("DP-2", true, false));
    s.until_switched(DP2, "the switch to HDR");

    assert_eq!(on, Response::Ok(Value::Null));
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    s.end();
}

/// m2-plan O8 (3.24): with DP-2 at 143.998 Hz and no mode of its size the rules allow HDR
/// in (m5b-plan H1a would take one), kokectl's `hdr on --save` is refused by the rules,
/// naming DP-2, the refresh and the limit; no color is written and nothing is saved. Once
/// `config.toml` raises the limit (`[outputs] hdr_max_refresh_hz = 144`) and the
/// configuration is reloaded, the same request switches DP-2 to HDR at 143.998 Hz.
#[test]
fn hdr_above_the_refresh_limit_is_refused_with_its_reason_until_the_limit_is_raised() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_DESK);
    let mut s = on_fast_only_desk(dir.path());
    s.until_no_flip_pending("the first frames are flipped");
    assert_eq!(s.refresh_of(DP2), 143_998);
    s.journal.take();

    let (code, message) = refusal(answer(&mut s.app, hdr_request("DP-2", true, true)));
    s.iterate(None);

    assert_eq!(code, ErrorCode::Refused, "{message}");
    for says in ["DP-2", "143.998 Hz", "60 Hz", "hdr_max_refresh_hz"] {
        assert!(message.contains(says), "{says}: {message}");
    }
    assert!(
        !s.journal
            .take()
            .iter()
            .any(|e| matches!(e, TtyEntry::ColorApply(_))),
        "no color is written"
    );
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    assert_eq!(
        fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        FAST_DESK,
        "nothing is saved"
    );

    fs::write(
        dir.path().join("config.toml"),
        "[outputs]\nhdr_max_refresh_hz = 144\n",
    )
    .expect("written");
    s.app
        .runtime
        .state_mut()
        .reload_config()
        .expect("the configuration is reloaded");
    s.iterate(None);
    let on = answer(&mut s.app, hdr_request("DP-2", true, false));
    s.until_switched(DP2, "the switch to HDR");

    assert_eq!(on, Response::Ok(Value::Null));
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    assert_eq!(s.refresh_of(DP2), 143_998);
    s.end();
}

/// The rules refuse what is asked (CP-M2-5): DP-2 switched to HDR at 143.998 Hz while
/// `config.toml` allowed it stays so when a reload lowers the limit again, as kokectl's
/// `outputs` tells, and stops no change of the other heads: kokectl powers every output off
/// and on again.
#[test]
fn hdr_shown_above_a_lowered_limit_stops_no_other_change() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_DESK);
    let config = dir.path().join("config.toml");
    fs::write(&config, "[outputs]\nhdr_max_refresh_hz = 144\n").expect("written");
    let mut s = on_fast_desk(dir.path());
    s.until_no_flip_pending("the first frames are flipped");
    let on = answer(&mut s.app, hdr_request("DP-2", true, false));
    s.until_switched(DP2, "the switch to HDR");
    assert_eq!(on, Response::Ok(Value::Null));

    fs::write(&config, "").expect("written");
    s.app
        .runtime
        .state_mut()
        .reload_config()
        .expect("the configuration is reloaded");
    s.iterate(None);
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10), "as it is");
    assert!(
        s.told_hdr("DP-2").0,
        "kokectl outputs tells the HDR it shows"
    );
    s.journal.take();
    let power = |s: &mut Session, on| {
        let response = answer(
            &mut s.app,
            Request::OutputPower {
                output: OutputSelector::All,
                on,
            },
        );
        s.iterate(None);
        response
    };

    assert_eq!(power(&mut s, false), Response::Ok(Value::Null));
    assert!(s.journal.take().contains(&TtyEntry::TurnOff));
    assert_eq!(power(&mut s, true), Response::Ok(Value::Null));
    s.until_switched(DP2, "DP-2 is on");
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    assert!(
        s.told_hdr("DP-2").0,
        "kokectl outputs, after the power cycle"
    );
    s.end();
}

/// m2-plan O8 (3.24): DP-2 at 143.998 Hz in SDR is asked for 60 Hz in HDR at once, and KMS
/// refuses the HDR color (its metadata blob cannot be made): DP-2 shows its new mode in
/// SDR, and the change says why, naming DP-2's HDR; it is not saved. The app no longer
/// wants HDR of DP-2, so a later change asks nothing of its color; asking for HDR again
/// switches it.
#[test]
fn a_color_refused_after_a_mode_change_leaves_the_new_mode_in_sdr_with_the_reason() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_DESK);
    let mut s = on_fast_desk(dir.path());
    s.until_no_flip_pending("the first frames are flipped");
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .fail_next_blob(Errno::NOSPC);
    let change = OutputChange {
        output: "DP-2".into(),
        settings: OutputSettings {
            mode: Some(ModeSpec {
                width: 600,
                height: 360,
                refresh_mhz: Some(60_000),
            }),
            hdr: Some(true),
            ..OutputSettings::default()
        },
        save: true,
    };

    let refused = s.app.change_output(&change);
    s.until_no_flip_pending("the new mode's first frame is flipped");

    let Err(OutputChangeError::StepsRefused(steps)) = &refused else {
        panic!("{refused:?}");
    };
    assert!(
        matches!(
            steps.as_slice(),
            [RefusedOutputStep {
                step: Step::Color(DesiredColor::Hdr(_)),
                ..
            }]
        ),
        "{steps:?}"
    );
    let message = refused.as_ref().expect_err("refused").to_string();
    assert!(
        message.contains("DP-2's HDR") && message.contains("KMS refused"),
        "{message}"
    );
    assert_eq!(s.refresh_of(DP2), 60_000, "the new mode");
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8), "in SDR");
    assert_eq!(*s.app.kms.written_on(DP2.0), super::SDR);
    assert_eq!(
        s.app.desired.get(DP2).expect("wanted").color,
        DesiredColor::Sdr,
        "HDR is no longer wanted"
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        FAST_DESK,
        "nothing is saved"
    );

    let scaled = answer(
        &mut s.app,
        Request::OutputScale {
            output: "DP-2".into(),
            scale: 2.0,
            save: false,
        },
    );
    assert_eq!(scaled, Response::Ok(Value::Null), "nothing of its color");
    s.until_no_flip_pending("the scale is drawn");

    let on = answer(&mut s.app, hdr_request("DP-2", true, false));
    s.until_switched(DP2, "the switch to HDR");

    assert_eq!(on, Response::Ok(Value::Null));
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    assert_eq!(s.refresh_of(DP2), 60_000);
    s.end();
}

/// A switch to HDR that KMS refuses on its way (its color commit) rolls back to SDR after
/// kokectl's answer: the app then takes DP-2 as SDR, so that asking for HDR again switches
/// it (rather than taking it as done).
#[test]
fn hdr_asked_again_after_a_switch_rolled_back_switches_again() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(SDR_DESK);
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);

    let first = answer(&mut s.app, hdr_request("DP-2", true, false));
    s.until_switched(DP2, "the switch rolls back");

    assert_eq!(first, Response::Ok(Value::Null), "the switch started");
    assert_eq!(
        s.shows_hdr(DP2),
        (false, ScanoutDepth::Bits8),
        "rolled back"
    );
    assert_eq!(
        s.told_hdr("DP-2"),
        (false, None),
        "kokectl outputs tells the SDR it went back to"
    );

    let again = answer(&mut s.app, hdr_request("DP-2", true, false));
    s.until_switched(DP2, "the second switch");

    assert_eq!(again, Response::Ok(Value::Null));
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    s.end();
}

/// cp-m5a-4 G2-3: after a switch to HDR rolled back, `kokectl output test` of a change of
/// another head takes DP-2 as its driver shows it, as the change itself would
/// (`follow_driven_colors`): DP-2 is TESTed in SDR with 8-bit buffers. The test changes
/// nothing the app wants or shows.
#[test]
fn output_test_after_a_rolled_back_switch_tests_the_head_in_sdr() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(SDR_DESK);
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    let first = answer(&mut s.app, hdr_request("DP-2", true, false));
    s.until_switched(DP2, "the switch rolls back");
    assert_eq!(first, Response::Ok(Value::Null), "the switch started");
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    let (desired, shown) = (s.app.desired.clone(), s.app.shown.clone());
    let wishes = format!("{:?}", s.app.wishes);

    let tested = s.app.test_outputs(&[OutputChange {
        output: "DP-4".into(),
        settings: OutputSettings {
            scale: Some(Scale120::from_f64_rounded(2.0).expect("a scale")),
            ..OutputSettings::default()
        },
        save: false,
    }]);

    let tested = tested.expect("KMS takes the heads");
    let dp2 = tested
        .outputs
        .iter()
        .find(|o| o.output == "DP-2")
        .expect("DP-2");
    assert!(!dp2.hdr, "{tested:?}");
    assert!(
        [
            Fourcc::Xrgb8888,
            Fourcc::Argb8888,
            Fourcc::Xbgr8888,
            Fourcc::Abgr8888
        ]
        .contains(&dp2.format.code),
        "{:?}",
        dp2.format
    );
    assert_eq!(s.app.desired, desired);
    assert_eq!(s.app.shown, shown);
    assert_eq!(format!("{:?}", s.app.wishes), wishes);
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// KMS drives the last head left no more in the mode chosen for its HDR: it is lit in the one
/// wanted for its SDR, which may be another.
#[test]
fn the_last_head_refused_in_hdr_is_lit_in_the_mode_wanted_for_sdr() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs(&FAST_HDR_DESK.replace("position = [600, 0]", "enabled = false"));
    let mut s = on_fast_desk(dir.path());
    s.until_no_flip_pending("the first frame is flipped");
    assert!(s.shows_hdr(DP2).0);
    let slow = mode_facts(600, 360, 60_000, true);
    s.app.kms.refuse_chains_in(DP2.0, slow);
    s.app.kms.set_connected(DP2.0, false);
    s.udev.connectors_changed();
    s.until_app("it went", |s| s.heads_on().is_empty());
    s.app.kms.set_connected(DP2.0, true);
    s.udev.connectors_changed();

    s.until_app("it is lit", |s| s.heads_on() == [DP2]);
    let shown = s.app.shown.enabled(DP2).expect("the head");
    assert_eq!(shown.mode.refresh_mhz, 143_998);
    assert_eq!(shown.color, DesiredColor::Sdr);
    s.end();
}

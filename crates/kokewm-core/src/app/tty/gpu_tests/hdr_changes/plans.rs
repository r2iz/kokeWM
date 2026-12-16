// SPDX-License-Identifier: GPL-3.0-or-later
//! m5b-plan H1a and Q4 (L2 on the fake KMS device, this machine's heads in small modes,
//! DP-2 with its masked EDID): `hdr on` of DP-2 at 143.998 Hz is one plan in 60 Hz (the
//! modeset, then the HDR color, then the first frame), `hdr off` brings 143.998 Hz back and
//! `hdr toggle` goes between them; a plan whose TEST, chain or HDR color KMS refuses leaves
//! DP-2 at 143.998 Hz in SDR, also when the plan is the start's or a hotplug's
//! (`outputs.toml` asks HDR of DP-2 at 143.998 Hz), after which HDR is no longer wanted.
//! Color-managed clients are told a new color once its first frame was shown, an image
//! description keeps what it was made with, and a switch that rolls back tells them nothing.

use koke_ipc::{ErrorCode, OutputSelector, Request, Response, Value};
use smithay::reexports::rustix::io::Errno;
use wayland_protocols::wp::color_management::v1::client::wp_color_manager_v1::{
    Primaries as WirePrimaries, TransferFunction,
};
use wayland_protocols::wp::color_management::v1::client::wp_image_description_v1::Cause;

use super::super::heads::{edid, on_desk};
use super::super::{LIMITS, Session, config, parts_on};
use super::{
    DP2, FAST_DESK, FAST_HDR_DESK, SDR_DESK, fast_desk, hdr_request, on_fast_desk, refusal,
    with_outputs,
};
use crate::app::ipc::answer;
use crate::app::output_change::{OutputChange, OutputChangeError, RefusedOutputStep};
use crate::app::output_config::Step;
use crate::app::profiles::OutputSettings;
use crate::app::profiles::file::load;
use crate::app::tty::changes::HDR_PLAN_UNDONE;
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::color::ConnectorColors as _;
use crate::backend::tty::color::writer::CommitMode;
use crate::output::configure::DesiredColor;
use crate::output::drm::ScanoutDepth;
use crate::testkit::client::{
    ClientColorManager, ClientColorOutput, ClientInformation, ImageDescriptionEvent,
    InformationEvent, OutputColorEvent, TestClient,
};
use crate::testkit::fake_tty::{ConfigRefusal, dp2_connector, mode_facts};
use crate::testkit::log_capture::capture;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

/// kokectl's `output DP-2 hdr toggle`.
fn toggle_request() -> Request {
    Request::OutputHdrToggle {
        output: "DP-2".into(),
        sdr_white: None,
        peak: None,
        min: None,
        save: false,
    }
}

/// The places of the first entries of `entries` that `matches` finds, in order.
fn first_of(entries: &[TtyEntry], matches: &[&dyn Fn(&TtyEntry) -> bool]) -> Vec<usize> {
    matches
        .iter()
        .map(|m| {
            entries
                .iter()
                .position(m)
                .unwrap_or_else(|| panic!("an entry missing from {entries:?}"))
        })
        .collect()
}

impl Session {
    /// kokectl's `request`, answered; then iterates until DP-2's switch is over and its
    /// frames are flipped.
    fn ask_dp2(&mut self, request: Request, what: &str) -> Response {
        let answered = answer(&mut self.app, request);
        self.until_switched(DP2, what);
        answered
    }

    /// How many times `entries` made DP-2's chain (a modeset of it).
    fn dp2_modesets(entries: &[TtyEntry]) -> usize {
        entries
            .iter()
            .filter(|e| matches!(e, TtyEntry::CreateChain { connector, .. } if *connector == DP2.0))
            .count()
    }
}

/// m5b-plan H1a (4.9): DP-2 at 143.998 Hz in SDR is asked for HDR: one plan in 60 Hz, its
/// steps in order: the modeset (DP-2's chain made anew), the HDR color written before the
/// first frame, then that first frame (a modeset commit). `--save` keeps HDR and the mode it
/// had (no HDR mode: it is chosen again from the rules). `hdr off` is the same plan back to
/// 143.998 Hz in SDR, and `hdr toggle` goes between the two.
#[test]
fn hdr_on_at_144_hz_is_one_plan_in_60_hz_and_hdr_off_brings_144_hz_back() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_DESK);
    let mut s = on_fast_desk(dir.path());
    s.until_no_flip_pending("the first frames are flipped");
    assert_eq!(s.refresh_of(DP2), 143_998);
    s.journal.take();

    let on = s.ask_dp2(hdr_request("DP-2", true, true), "the plan to HDR");

    assert_eq!(on, Response::Ok(Value::Null));
    assert_eq!(s.refresh_of(DP2), 60_000);
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    let entries = s.journal.take();
    assert_eq!(
        Session::dp2_modesets(&entries),
        1,
        "one modeset: {entries:?}"
    );
    let hdr_writes = entries
        .iter()
        .filter(|e| matches!(e, TtyEntry::ColorApply(state) if state.max_bpc == 10))
        .count();
    assert_eq!(hdr_writes, 1, "one color commit: {entries:?}");
    let order = first_of(
        &entries,
        &[
            &|e| matches!(e, TtyEntry::CreateChain { connector, .. } if *connector == DP2.0),
            &|e| matches!(e, TtyEntry::ColorApply(state) if state.max_bpc == 10),
            &|e| matches!(e, TtyEntry::Queue { modeset: true }),
        ],
    );
    assert!(
        order.is_sorted(),
        "the modeset, the color, the first frame: {entries:?}"
    );
    let saved = load(dir.path()).expect("readable").expect("a file");
    let dp2 = saved.outputs[1].settings;
    assert_eq!(dp2.hdr, Some(true));
    assert_eq!(
        dp2.mode.and_then(|m| m.refresh_mhz),
        Some(143_998),
        "the SDR mode is kept"
    );
    assert_eq!(dp2.hdr_mode, None);

    let off = s.ask_dp2(hdr_request("DP-2", false, false), "the plan to SDR");

    assert_eq!(off, Response::Ok(Value::Null));
    assert_eq!(s.refresh_of(DP2), 143_998, "the mode before hdr on");
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    assert_eq!(Session::dp2_modesets(&s.journal.take()), 1);

    assert_eq!(
        s.ask_dp2(toggle_request(), "toggled on"),
        Response::Ok(Value::Null)
    );
    assert_eq!((s.refresh_of(DP2), s.shows_hdr(DP2).0), (60_000, true));
    assert_eq!(
        s.ask_dp2(toggle_request(), "toggled off"),
        Response::Ok(Value::Null)
    );
    assert_eq!((s.refresh_of(DP2), s.shows_hdr(DP2).0), (143_998, false));
    s.end();
}

/// m5b-plan H1a: KMS refuses the plan's HDR color after its modeset (its metadata blob
/// cannot be made): the plan is undone whole, and DP-2 is back at 143.998 Hz in SDR; the
/// change says why, naming DP-2's HDR, with a WARN, and nothing is saved.
#[test]
fn a_refused_hdr_color_after_the_modeset_brings_144_hz_back_in_sdr() {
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
            hdr: Some(true),
            ..OutputSettings::default()
        },
        save: true,
    };
    let (refused, log) = capture(|| s.app.change_output(&change));
    s.until_no_flip_pending("the old mode's first frame is flipped");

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
    assert_eq!(log.lines(HDR_PLAN_UNDONE).len(), 1, "{log:?}");
    assert_eq!(s.refresh_of(DP2), 143_998, "back to the mode before");
    assert_eq!(s.shows_hdr(DP2), (false, ScanoutDepth::Bits8));
    assert_eq!(*s.app.kms.written_on(DP2.0), super::super::SDR);
    let wanted = s.app.desired.get(DP2).copied().expect("wanted");
    assert_eq!(
        (wanted.mode.refresh_mhz, wanted.color),
        (143_998, DesiredColor::Sdr)
    );
    assert_eq!(s.app.shown.get(DP2).copied(), Some(wanted));
    assert_eq!(
        std::fs::read_to_string(dir.path().join("outputs.toml")).expect("the file"),
        FAST_DESK,
        "nothing is saved"
    );
    s.end();
}

impl Session {
    /// DP-2, which KMS refused HDR of as it was made in HDR's 60 Hz, is back at 143.998 Hz
    /// in SDR, and the app wants what it shows: powering DP-4 off and on again (a change
    /// unrelated to DP-2) asks nothing of DP-2's color or mode.
    fn assert_dp2_unwished_hdr_at_144_hz(&mut self, what: &str) {
        self.until_no_flip_pending("the frames are flipped");
        assert_eq!(self.refresh_of(DP2), 143_998, "{what}: SDR's mode");
        assert_eq!(self.shows_hdr(DP2), (false, ScanoutDepth::Bits8), "{what}");
        let wanted = self.app.desired.get(DP2).copied().expect("wanted");
        assert_eq!(
            (wanted.mode.refresh_mhz, wanted.color),
            (143_998, DesiredColor::Sdr),
            "{what}"
        );
        assert_eq!(self.app.desired, self.app.shown, "{what}");
        self.journal.take();
        for on in [false, true] {
            let power = Request::OutputPower {
                output: OutputSelector::Named("DP-4".into()),
                on,
            };
            assert_eq!(
                answer(&mut self.app, power),
                Response::Ok(Value::Null),
                "{what}: DP-4 powered {on}"
            );
            self.until_no_flip_pending("DP-4's power is carried out");
        }
        let entries = self.journal.take();
        assert_eq!(Session::dp2_modesets(&entries), 0, "{what}: {entries:?}");
        assert!(
            !entries
                .iter()
                .any(|e| matches!(e, TtyEntry::ColorApply(state) if state.max_bpc == 10)),
            "{what}: no HDR written: {entries:?}"
        );
        assert_eq!(self.refresh_of(DP2), 143_998, "{what}");
    }
}

/// m5b-plan H1a with ADR-029 decision 35: `outputs.toml` asks HDR of DP-2, whose mode is
/// 143.998 Hz, so the start makes it in 60 Hz for HDR; KMS refuses its HDR color (the
/// metadata blob cannot be made). The plan is undone whole: DP-2 starts at 143.998 Hz in
/// SDR, and HDR is no longer wanted of it.
#[test]
fn an_hdr_color_refused_at_the_start_leaves_144_hz_in_sdr() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_HDR_DESK);
    let path = dir.path().to_str().expect("a UTF-8 path");
    let cfg = config(&["--config-dir", path]);
    let journal = TtyJournal::new();
    let (parts, validation) = parts_on(&cfg, LIMITS, &journal, DeviceState::new(), fast_desk());
    parts
        .kms
        .color_kms()
        .borrow_mut()
        .fail_next_blob(Errno::NOSPC);

    let mut s = Session::from_parts(&cfg, parts, journal, validation);

    s.assert_dp2_unwished_hdr_at_144_hz("at the start");
    s.end();
}

/// m5b-plan H1a with ADR-029 decision 35: DP-2, asked in HDR by `outputs.toml` at
/// 143.998 Hz, is plugged in after the start, so it is made in 60 Hz for HDR; KMS refuses
/// its HDR color (the metadata blob cannot be made). DP-2 comes at 143.998 Hz in SDR, and
/// HDR is no longer wanted of it.
#[test]
fn an_hdr_color_refused_as_a_head_comes_leaves_144_hz_in_sdr() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_HDR_DESK);
    let path = dir.path().to_str().expect("a UTF-8 path");
    let mut heads = fast_desk();
    heads[1].connector.connected = false;
    let mut s = Session::start_heads(&["--config-dir", path], LIMITS, heads);
    s.until_no_flip_pending("the first frames are flipped");
    assert!(!s.driven().contains_key(&DP2), "DP-2 is not plugged in");
    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .fail_next_blob(Errno::NOSPC);

    s.app.kms.set_connected(DP2.0, true);
    s.udev.connectors_changed();
    s.until_app("DP-2 comes", |s| s.driven().contains_key(&DP2));

    s.assert_dp2_unwished_hdr_at_144_hz("plugged in");
    s.end();
}

/// m5b-plan H1a: a plan the TEST of the whole device refuses is not started (no color is
/// written, DP-2 is not touched), and one whose new chain KMS refuses is rolled back by the
/// configurator: either way DP-2 stays at 143.998 Hz in SDR, and kokectl says why.
#[test]
fn a_plan_the_test_or_its_chain_refuses_leaves_144_hz_in_sdr() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    for refusal_of in ["the TEST", "the chain"] {
        let dir = with_outputs(FAST_DESK);
        let mut s = on_fast_desk(dir.path());
        s.until_no_flip_pending("the first frames are flipped");
        match refusal_of {
            "the TEST" => s.app.kms.refuse_configurations(ConfigRefusal::Mode {
                connector: DP2.0,
                mode: mode_facts(600, 360, 60_000, true),
            }),
            _ => s.app.kms.refuse_prepared_chains(DP2.0),
        }
        s.journal.take();

        let answered = answer(&mut s.app, hdr_request("DP-2", true, false));
        s.until_no_flip_pending("the frames are flipped");

        let (code, message) = refusal(answered);
        assert!(
            matches!(code, ErrorCode::Refused | ErrorCode::Failed),
            "{refusal_of}: {code:?} {message}"
        );
        assert!(
            !message.contains("hdr_max_refresh_hz"),
            "{refusal_of}: KMS's refusal, not the rules': {message}"
        );
        assert_eq!(s.refresh_of(DP2), 143_998, "{refusal_of}");
        assert_eq!(
            s.shows_hdr(DP2),
            (false, ScanoutDepth::Bits8),
            "{refusal_of}"
        );
        let entries = s.journal.take();
        assert!(
            !entries
                .iter()
                .any(|e| matches!(e, TtyEntry::ColorApply(state) if state.max_bpc == 10)),
            "{refusal_of}: no HDR written: {entries:?}"
        );
        s.end();
    }
}

/// What a client sees of DP-2's color: its color object and the information of a new
/// image description of it.
struct ColorClient {
    client: TestClient,
    manager: ClientColorManager,
    output: ClientColorOutput,
}

impl ColorClient {
    /// A client with a manager of version 3 and DP-2's color object, its log taken.
    fn new(s: &mut Session) -> Self {
        let mut client = s.connect();
        let manager = client.bind_color_manager(3).expect("a manager");
        s.until(&mut client, "the outputs are named", |_, c| {
            c.output_index("DP-2").is_ok()
        });
        let index = client.output_index("DP-2").expect("DP-2 is bound");
        let output = client.get_color_output(manager, index).expect("a request");
        synced(s, &mut client);
        client.take_output_color_log();
        Self {
            client,
            manager,
            output,
        }
    }

    /// Asks for a new image description of DP-2 and its information.
    fn ask_information(&mut self, s: &mut Session) -> ClientInformation {
        let description = self
            .client
            .get_color_output_description(self.output)
            .expect("a request");
        let information = self.client.get_information(description).expect("a request");
        s.until(&mut self.client, "the information is told", |_, c| {
            c.information_events(information).last() == Some(&InformationEvent::Done)
        });
        information
    }
}

/// Iterates until the compositor answered everything `client` sent so far.
fn synced(s: &mut Session, client: &mut TestClient) {
    let token = client.sync();
    s.until(client, "the client is synced", |_, c| c.is_synced(token));
}

/// The transfer function and the luminances of `told`.
fn tf_and_luminances(told: &[InformationEvent]) -> (Option<u32>, Option<[u32; 3]>) {
    let tf = told.iter().find_map(|e| match e {
        InformationEvent::TfNamed(tf) => Some(*tf),
        _ => None,
    });
    let luminances = told.iter().find_map(|e| match e {
        InformationEvent::Luminances(l) => Some(*l),
        _ => None,
    });
    (tf, luminances)
}

/// m5b-plan Q4 (4.3, ADR-029 decision 34): a client follows DP-2's color. Its description
/// in SDR is gamma22 on sRGB with DP-2's EDID primaries as the target; `hdr on` is told
/// (`image_description_changed`, then one `wl_output.done`) only once the switch's first
/// frame was shown, after which a new description is st2084_pq on BT.2020 with the
/// profile's SDR white; the description asked before still tells SDR; a change of the SDR
/// white is told again; and a switch that rolls back tells nothing.
#[test]
fn color_clients_are_told_a_new_color_once_its_first_frame_was_shown() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(SDR_DESK);
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let mut c = ColorClient::new(&mut s);
    let display = HeadFacts::read(dp2_connector(), Some(&edid("DP-2")))
        .primaries
        .expect("DP-2's EDID states its primaries");
    let million = |[x, y]: [f64; 2]| [(x * 1e6).round() as i32, (y * 1e6).round() as i32];
    let [r, g, b, w] = [
        display.red(),
        display.green(),
        display.blue(),
        display.white(),
    ]
    .map(million);
    let target =
        InformationEvent::TargetPrimaries([r[0], r[1], g[0], g[1], b[0], b[1], w[0], w[1]]);
    let sdr = c.ask_information(&mut s);
    let told = c.client.information_events(sdr).to_vec();
    assert_eq!(
        tf_and_luminances(&told),
        (
            Some(TransferFunction::Gamma22.into()),
            Some([2000, 203, 203])
        )
    );
    assert!(told.contains(&target), "{told:?}");

    answer(&mut s.app, hdr_request("DP-2", true, false));
    let mut told_while_unshown = Vec::new();
    s.until(&mut c.client, "the switch is over", |s, client| {
        let h = s.app.heads.get(DP2).expect("DP-2");
        if h.hdr.presented() == h.hdr.colors().sdr() {
            told_while_unshown.extend(client.output_color_log().iter().copied());
        }
        !h.hdr.held()
    });
    synced(&mut s, &mut c.client);

    assert!(told_while_unshown.is_empty(), "{told_while_unshown:?}");
    let index = c.client.output_index("DP-2").expect("DP-2");
    assert_eq!(
        c.client.take_output_color_log(),
        [
            OutputColorEvent::Changed(c.output),
            OutputColorEvent::Done(index)
        ]
    );
    let hdr = c.ask_information(&mut s);
    let told = c.client.information_events(hdr).to_vec();
    assert_eq!(
        tf_and_luminances(&told),
        (
            Some(TransferFunction::St2084Pq.into()),
            Some([0, 10_000, 250])
        )
    );
    assert!(
        told.contains(&InformationEvent::PrimariesNamed(
            WirePrimaries::Bt2020.into()
        )),
        "{told:?}"
    );
    assert!(told.contains(&target), "{told:?}");
    assert_eq!(
        tf_and_luminances(c.client.information_events(sdr)).0,
        Some(TransferFunction::Gamma22.into()),
        "the old description tells what it was made with"
    );

    let whiter = Request::OutputHdr {
        output: "DP-2".into(),
        on: true,
        sdr_white: Some(300.0),
        peak: None,
        min: None,
        save: false,
    };
    s.ask_dp2(whiter, "the switch to another SDR white");
    synced(&mut s, &mut c.client);
    assert_eq!(
        c.client.take_output_color_log(),
        [
            OutputColorEvent::Changed(c.output),
            OutputColorEvent::Done(index)
        ]
    );
    let white = c.ask_information(&mut s);
    assert_eq!(
        tf_and_luminances(c.client.information_events(white)).1,
        Some([0, 10_000, 300])
    );

    s.app
        .kms
        .color_kms()
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);
    s.ask_dp2(hdr_request("DP-2", false, false), "the switch rolls back");
    synced(&mut s, &mut c.client);
    assert_eq!(
        s.shows_hdr(DP2),
        (true, ScanoutDepth::Bits10),
        "rolled back"
    );
    assert_eq!(c.client.take_output_color_log(), [], "nothing new is shown");
    s.end();
}

/// m5b-plan Q4 with H1a (ADR-019: a modeset makes the head anew): `hdr on` of DP-2 at
/// 143.998 Hz is a plan with a modeset, so DP-2's output goes and comes again: the color
/// object of the old one is inert (`failed(no_output)`), and the new output, bound anew, is
/// advertised in HDR10 from its start.
#[test]
fn an_hdr_plan_with_a_modeset_makes_the_output_anew_for_color_clients() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_DESK);
    let mut s = on_fast_desk(dir.path());
    s.until_no_flip_pending("the first frames are flipped");
    let mut c = ColorClient::new(&mut s);
    let before = c.client.output_index("DP-2").expect("DP-2");

    s.ask_dp2(hdr_request("DP-2", true, false), "the plan to HDR");
    s.until(&mut c.client, "the new DP-2 is bound", |_, client| {
        client
            .output_index("DP-2")
            .is_ok_and(|index| index != before)
    });
    synced(&mut s, &mut c.client);

    let old = c
        .client
        .get_color_output_description(c.output)
        .expect("a request");
    synced(&mut s, &mut c.client);
    assert_eq!(
        c.client.image_description_events(old),
        [ImageDescriptionEvent::Failed(Cause::NoOutput.into())]
    );
    let manager = c.manager;
    let index = c.client.output_index("DP-2").expect("DP-2");
    c.output = c
        .client
        .get_color_output(manager, index)
        .expect("a request");
    let hdr = c.ask_information(&mut s);
    assert_eq!(
        tf_and_luminances(c.client.information_events(hdr)),
        (
            Some(TransferFunction::St2084Pq.into()),
            Some([0, 10_000, 203])
        )
    );
    s.end();
}

/// CP-M5b-2 I4-02 (ADR-029 decision 35): DP-2, asked HDR at 143.998 Hz by `outputs.toml`,
/// shows it in HDR's 60 Hz; after a VT switch KMS refuses the HDR state the activation
/// writes (another session left the connector SDR), so the activation is retried with SDR.
/// Without a kokectl request, DP-2 goes back to the mode SDR asks, 143.998 Hz, and the app
/// wants what it shows: HDR is no longer wanted of it, and a later change asks nothing of
/// DP-2 (as `assert_dp2_unwished_hdr_at_144_hz`).
#[test]
fn an_hdr_color_refused_at_an_activation_leaves_144_hz_in_sdr() {
    use crate::testkit::fake_color_kms::dp2;

    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_HDR_DESK);
    let mut s = on_fast_desk(dir.path());
    s.until_no_flip_pending("the first frames are flipped");
    assert_eq!(s.refresh_of(DP2), 60_000);
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));
    s.pause();
    let color = s.app.kms.color_kms();
    color
        .borrow_mut()
        .set_value(dp2::CONNECTOR, dp2::COLORSPACE, 0);
    color
        .borrow_mut()
        .refuse_next(CommitMode::Test, Errno::INVAL);

    let ((), log) = capture(|| {
        s.activate();
        s.until_app("the session is active again", |s| s.app.session.is_active());
    });
    assert_eq!(
        log.lines("the desired color cannot be written; activating with SDR")
            .len(),
        1,
        "the activation falls back"
    );

    s.assert_dp2_unwished_hdr_at_144_hz("after the activation");
    s.end();
}

/// CP-M5b-2 I4-03 (J-2659): DP-2 offers 600x360 at 60, 120 and 143.998 Hz and is asked HDR
/// at 143.998 Hz while `config.toml` allows HDR up to 120 Hz: it shows HDR at 120 Hz. A
/// reload lowers the limit to 60 Hz: what it shows stays (no modeset as DP-4 is powered off
/// and on); lowered to 30 Hz, below every mode of its size, it still stays, and changes of
/// the other heads are carried out, not refused by the rules.
#[test]
fn hdr_chosen_for_a_faster_mode_stays_under_a_lowered_limit() {
    let _slot = koke_gpu::testing::GpuSlot::acquire();
    let dir = with_outputs(FAST_HDR_DESK);
    let config = dir.path().join("config.toml");
    std::fs::write(&config, "[outputs]\nhdr_max_refresh_hz = 120\n").expect("written");
    let mut heads = fast_desk();
    heads[1].connector.modes = vec![
        mode_facts(600, 360, 60_000, true),
        mode_facts(600, 360, 120_000, false),
        mode_facts(600, 360, 143_998, false),
    ];
    let path = dir.path().to_str().expect("a UTF-8 path");
    let mut s = Session::start_heads(&["--config-dir", path], LIMITS, heads);
    s.until_no_flip_pending("the first frames are flipped");
    assert_eq!(
        s.refresh_of(DP2),
        120_000,
        "the fastest mode HDR is allowed in"
    );
    assert_eq!(s.shows_hdr(DP2), (true, ScanoutDepth::Bits10));

    for limit in ["60", "30"] {
        std::fs::write(
            &config,
            format!("[outputs]\nhdr_max_refresh_hz = {limit}\n"),
        )
        .expect("written");
        s.app
            .runtime
            .state_mut()
            .reload_config()
            .expect("the configuration is reloaded");
        s.iterate(None);
        s.until_no_flip_pending("the reload is carried out");
        s.journal.take();
        for on in [false, true] {
            let power = Request::OutputPower {
                output: OutputSelector::Named("DP-4".into()),
                on,
            };
            assert_eq!(
                answer(&mut s.app, power),
                Response::Ok(Value::Null),
                "limit {limit}: DP-4 powered {on}"
            );
            s.until_no_flip_pending("DP-4's power is carried out");
        }
        let entries = s.journal.take();
        assert_eq!(
            Session::dp2_modesets(&entries),
            0,
            "limit {limit}: {entries:?}"
        );
        assert_eq!(s.refresh_of(DP2), 120_000, "limit {limit}");
        assert_eq!(
            s.shows_hdr(DP2),
            (true, ScanoutDepth::Bits10),
            "limit {limit}"
        );
    }
    s.end();
}

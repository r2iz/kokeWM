// SPDX-License-Identifier: GPL-3.0-or-later
//! M2 B4: the TTY mode drives this machine's three heads on the fake KMS device (small
//! modes, DP-2 with its masked EDID): `outputs.toml` decides which are on, where, at which
//! scale and in which color; only the disabled head is off; each head is paced by its own
//! CRTC's vblanks, which time the presentation feedback and fifo barriers of what it shows;
//! a cursor at the seam is drawn on both heads;
//! the model of the outputs survives a pause and an activation, which tries again a head
//! KMS refused; and the backend turns heads off and on through the configurator, their
//! layer surfaces with them.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use koke_geom::{Point, Rect};
use koke_gpu::testing::GpuSlot;
use koke_resource::census::CensusSnapshot;
use koke_time::Clock;
use smithay::backend::drm::DrmEventTime;
use tracing::Level;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer;

use super::{LIMITS, Session, one_line};
use crate::app::census_keys::{OUTPUT_GLOBALS, TTY_OUTPUTS};
use crate::app::cli::ValidationMode;
use crate::app::clock::MonotonicClock;
use crate::app::control::{BackendControl, ConfigureMode, ControlError};
use crate::app::policy::bridge::Effect;
use crate::app::selfcheck::ExitStatus;
use crate::app::stop::Stop;
use crate::app::tty::hotplug;
use crate::app::tty::outputs::{HeadFacts, ScanoutModifiers};
use crate::backend::tty::color::ConnectorColors as _;
use crate::backend::tty::output_choice::ConnectorFacts;
use crate::input::{InputEvent, OutputId};
use crate::output::configure::{ConfigureError, HeadId, KmsStep, Mode};
use crate::output::drm::ScanoutDepth;
use crate::testkit::client::{FeedbackEvent, LayerSpec, PresentedFeedback, ShmContents};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_cursor::FakeCursorTheme;
use crate::testkit::fake_scanout::CommitFailure;
use crate::testkit::fake_tty::{
    CRTCS, dp2_connector, dp4_connector, hdmi_a2_connector, mode_facts,
};
use crate::testkit::log_capture::capture;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};
use crate::wm::ops::WmOp;

const HDMI: HeadId = HeadId(548);
const DP2: HeadId = HeadId(521);
const DP4: HeadId = HeadId(535);

/// The masked EDID of this machine's monitor on `connector`.
pub(super) fn edid(connector: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/edid/{connector}.bin",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// `connector` in one small mode at 60 Hz.
pub(super) fn small(connector: ConnectorFacts, width: u16, height: u16) -> ConnectorFacts {
    ConnectorFacts {
        modes: vec![mode_facts(width, height, 60_000, true)],
        ..connector
    }
}

/// This machine's three heads in small modes: HDMI-A-2 and DP-4 without EDIDs, DP-2 with
/// its masked EDID (its monitor, and its HDR sink).
pub(super) fn desk() -> Vec<HeadFacts> {
    vec![
        HeadFacts::read(small(hdmi_a2_connector(), 320, 240), None),
        HeadFacts::read(small(dp2_connector(), 600, 360), Some(&edid("DP-2"))),
        HeadFacts::read(small(dp4_connector(), 320, 240), None),
    ]
}

/// `outputs.toml`: HDMI-A-2 off; DP-2 (by its EDID's make and model) at the origin at 1.5
/// in HDR; DP-4 to its right.
const OUTPUTS_TOML: &str = r#"
[[output]]
match = { connector = "HDMI-A-2" }
enabled = false

[[output]]
match = { make = "IOC", model = "27M2V" }
scale = 1.5
position = [0, 0]
hdr = true

[[output]]
match = { connector = "DP-4" }
position = [400, 0]
"#;

/// A session on [`desk`] with the configuration directory `dir`.
pub(super) fn on_desk(dir: &Path, args: &[&str]) -> Session {
    let dir = dir.to_str().expect("a UTF-8 path");
    let args: Vec<&str> = ["--config-dir", dir]
        .into_iter()
        .chain(args.iter().copied())
        .collect();
    Session::start_heads(&args, LIMITS, desk())
}

/// A configuration directory with [`OUTPUTS_TOML`].
fn with_outputs_toml() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a directory");
    std::fs::write(dir.path().join("outputs.toml"), OUTPUTS_TOML).expect("written");
    dir
}

impl Session {
    /// The driven heads, by head: their outputs' ids and their CRTCs.
    pub(super) fn driven(&self) -> BTreeMap<HeadId, (OutputId, u32)> {
        self.app
            .heads
            .iter()
            .map(|(head, h)| (head, (h.id, h.crtc)))
            .collect()
    }

    /// Iterates until no head has a flip pending.
    pub(super) fn until_no_flip_pending(&mut self, what: &str) {
        self.until_app(what, |s| {
            s.app.heads.ids().into_iter().all(|head| {
                !s.app
                    .heads
                    .get_mut(head)
                    .expect("a head")
                    .output
                    .presenter_mut()
                    .flip_pending()
            })
        });
    }

    /// The census as the app counts it.
    pub(super) fn census(&self) -> CensusSnapshot {
        self.app.runtime.state().census().snapshot()
    }

    /// Where output `id` is shown, its scale and its size, as the state has its frame.
    pub(super) fn layout(&self, id: OutputId) -> (i32, i32, f64, i32, i32) {
        let frame = self
            .app
            .runtime
            .state()
            .output_frame(id)
            .expect("the output's frame");
        let rect = frame.logical_rect();
        (
            rect.left(),
            rect.top(),
            frame.scale().as_f64(),
            rect.width(),
            rect.height(),
        )
    }

    /// The depth of `head`'s scanout buffers.
    fn depth(&mut self, head: HeadId) -> ScanoutDepth {
        self.app
            .heads
            .get_mut(head)
            .expect("the head")
            .output
            .presenter_mut()
            .depth()
    }

    /// Whether the flip of driven `head`'s queued frame is pending.
    fn flip_pending_of(&mut self, head: HeadId) -> bool {
        self.app
            .heads
            .get_mut(head)
            .expect("the head")
            .output
            .presenter_mut()
            .flip_pending()
    }

    /// Iterates until the GPU has finished the frame `head` queued last (a display flips a
    /// frame only then).
    fn until_drawn(&mut self, head: HeadId) {
        self.until_app("the head's frame is drawn", |s| {
            let completed = s.app.runtime.completed().expect("the GPU");
            s.app
                .heads
                .get_mut(head)
                .expect("the head")
                .output
                .presenter_mut()
                .last_queued()
                .is_some_and(|q| q.frame.gpu_work.is_none_or(|p| completed >= p))
        });
    }

    /// Delivers the vblank of `head`'s pending flip, stamped now, once the GPU has finished
    /// its frame; nothing while no flip is pending or the GPU is not done.
    pub(super) fn flip_once_drawn(&mut self, head: HeadId) {
        let Some(h) = self.app.heads.get_mut(head) else {
            return;
        };
        let crtc = h.crtc;
        let presenter = h.output.presenter_mut();
        let completed = self.app.runtime.completed().expect("the GPU");
        let drawn = presenter.flip_pending()
            && presenter
                .last_queued()
                .is_some_and(|q| q.frame.gpu_work.is_none_or(|p| completed >= p));
        if drawn {
            let now = self.monotonic_vblank_time();
            self.deliver_vblank_on(crtc, now);
        }
    }

    /// Turns DP-4 off and on again through the configurator (its first frame then pending
    /// on the CRTC it had).
    fn turn_dp4_off_and_on(&mut self) {
        self.app
            .configure_outputs(ConfigureMode::Apply, &[KmsStep::Disable(DP4)])
            .expect("DP-4 turned off");
        assert!(self.app.heads.get(DP4).is_none(), "DP-4 is let go");
        self.turn_dp4_on();
    }

    /// Turns DP-4 on through the configurator, on the CRTC it had.
    fn turn_dp4_on(&mut self) {
        self.app
            .configure_outputs(
                ConfigureMode::Apply,
                &[KmsStep::Enable {
                    head: DP4,
                    mode: dp4_mode(),
                }],
            )
            .expect("DP-4 turned on");
        assert_eq!(
            self.app.heads.get(DP4).expect("DP-4").crtc,
            CRTCS[2],
            "the CRTC before"
        );
        assert!(self.flip_pending_of(DP4), "the new chain's first frame");
    }
}

/// DP-4's mode on [`desk`].
fn dp4_mode() -> Mode {
    Mode {
        size: koke_geom::Size::new(320, 240).expect("a size"),
        refresh_mhz: 60_000,
    }
}

/// A vblank event without a time, as amdgpu sends the first one of a CRTC lit from planes
/// without a framebuffer (judgment-log 143.5).
const NO_TIME: DrmEventTime = DrmEventTime::Monotonic(Duration::ZERO);

/// m2-plan B4: `outputs.toml` drives DP-2 (found by its EDID) and DP-4, and only HDMI-A-2,
/// which it turns off, is off: no chain is made for it. DP-2 shows HDR at 1.5 (its
/// connector's color, its 10-bit buffers), DP-4 SDR to its right; each head is paced by
/// its own CRTC's vblanks.
#[test]
fn three_heads_start_as_outputs_toml_asks_and_only_the_disabled_one_is_off() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &["--census-check"]);

    let created: Vec<u32> = s
        .journal
        .entries()
        .iter()
        .filter_map(|e| match e {
            TtyEntry::CreateChain { connector, .. } => Some(*connector),
            _ => None,
        })
        .collect();
    assert_eq!(created, [DP2.0, DP4.0], "no chain for HDMI-A-2");
    let driven = s.driven();
    assert_eq!(
        driven.keys().copied().collect::<Vec<_>>(),
        [DP2, DP4],
        "the heads outputs.toml enables"
    );
    assert_eq!(driven[&DP2].1, dp2::CRTC);
    assert_eq!(driven[&DP4].1, CRTCS[2]);
    let kms_crtcs: Vec<u32> = s.app.kms.driven().keys().copied().collect();
    assert_eq!(kms_crtcs, [dp2::CRTC, CRTCS[2]], "KMS drives two CRTCs");
    assert_eq!(s.layout(driven[&DP2].0), (0, 0, 1.5, 400, 240));
    assert_eq!(s.layout(driven[&DP4].0), (400, 0, 1.0, 320, 240));
    let color = s.app.kms.color_kms();
    assert_eq!(
        color.borrow().value(DP2.0, dp2::COLORSPACE),
        Some(dp2::BT2020_RGB),
        "HDR on DP-2"
    );
    assert_eq!(
        color.borrow().value(DP4.0, dp2::COLORSPACE),
        Some(0),
        "SDR on DP-4"
    );
    assert_eq!(color.borrow().value(HDMI.0, dp2::COLORSPACE), None);
    assert_eq!(s.depth(DP2), ScanoutDepth::Bits10);
    assert_eq!(s.depth(DP4), ScanoutDepth::Bits8);
    assert_eq!(s.census().count(TTY_OUTPUTS), 2);

    // Each head's first frame is pending on its own CRTC: DP-4's vblank flips DP-4's only.
    let pending = |s: &mut Session, head: HeadId| {
        s.app
            .heads
            .get_mut(head)
            .expect("the head")
            .output
            .presenter_mut()
            .flip_pending()
    };
    assert!(pending(&mut s, DP2) && pending(&mut s, DP4));
    s.auto_flip = false;
    s.until_app("DP-4's frame is done", |s| {
        let completed = s.app.runtime.completed().expect("the GPU");
        s.app
            .heads
            .get_mut(DP4)
            .expect("DP-4")
            .output
            .presenter_mut()
            .last_queued()
            .is_some_and(|q| q.frame.gpu_work.is_none_or(|p| completed >= p))
    });
    let now = s.monotonic_vblank_time();
    s.deliver_vblank_on(CRTCS[2], now);
    assert!(!pending(&mut s, DP4), "DP-4 flipped");
    assert!(pending(&mut s, DP2), "DP-2 waits for its own vblank");
    s.auto_flip = true;

    s.app.stop.stop(Stop::Requested);
    let (status, log) = capture(|| s.exit(true, ValidationMode::Fatal));
    assert_eq!(
        status.expect("a clean exit"),
        ExitStatus::Success,
        "{log:?}"
    );
    assert_eq!(one_line(&log, "exit").field("census"), Some("ok"));
}

/// m2-plan 3.23: without an `outputs.toml` the first one is written from the defaults, and
/// every connected head is driven, side by side.
#[test]
fn a_start_without_outputs_toml_writes_the_first_and_drives_every_head() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let s = on_desk(dir.path(), &[]);

    let driven = s.driven();
    assert_eq!(driven.keys().copied().collect::<Vec<_>>(), [DP2, DP4, HDMI]);
    let written = std::fs::read_to_string(dir.path().join("outputs.toml")).expect("outputs.toml");
    assert_eq!(written.matches("\n[[output]]\n").count(), 3, "{written}");
    assert!(written.contains("model = \"27M2V\""), "{written}");
    let lefts: Vec<i32> = [HDMI, DP2, DP4]
        .iter()
        .map(|head| s.layout(driven[head].0).0)
        .collect();
    assert_eq!(
        lefts,
        [0, 320, 920],
        "side by side in the connectors' order"
    );
    s.end();
}

/// m2-plan 3.21: a VT round trip keeps the model of the outputs: the same outputs at the
/// same places, the same heads on the same CRTCs, HDMI-A-2 still off, DP-2 still in HDR;
/// each head's first commit after the activation is a modeset (the activation turned every
/// connector off), and the census is as at the pause.
#[test]
fn the_model_of_the_outputs_survives_a_pause_and_an_activation() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let driven = s.driven();
    let layouts: Vec<_> = driven.values().map(|(id, _)| s.layout(*id)).collect();
    let desired = s.app.desired.clone();
    let hdr_state = *s.app.kms.written_on(DP2.0);
    s.journal.take();

    s.pause();
    for _ in 0..3 {
        s.iterate(None);
    }
    s.activate();
    s.until_app("each head queued its resume's frame", |s| {
        let queues = s.journal.entries();
        queues
            .iter()
            .filter(|e| matches!(e, TtyEntry::Queue { .. }))
            .count()
            >= 2
    });
    s.until_no_flip_pending("the resume's frames are flipped");
    assert!(s.app.session.deadline().is_some(), "the comparison is due");
    let (_, log) = capture(|| {
        s.until_app("the census is compared", |s| {
            s.app.session.deadline().is_none()
        });
    });

    assert_eq!(
        s.driven(),
        driven,
        "the same outputs on the same heads and CRTCs"
    );
    let after: Vec<_> = driven.values().map(|(id, _)| s.layout(*id)).collect();
    assert_eq!(after, layouts);
    assert_eq!(s.app.desired, desired);
    assert_eq!(*s.app.kms.written_on(DP2.0), hdr_state, "DP-2 still in HDR");
    assert_eq!(s.depth(DP2), ScanoutDepth::Bits10);
    let entries = s.journal.take();
    let modesets = entries
        .iter()
        .filter(|e| **e == TtyEntry::Queue { modeset: true })
        .count();
    assert_eq!(modesets, 2, "one modeset per head: {entries:?}");
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, TtyEntry::CreateChain { .. })),
        "no head is made anew: {entries:?}"
    );
    let compared = one_line(&log, "census after resume");
    assert_eq!(compared.field("changes"), Some("[]"), "{compared:?}");
    s.end();
}

/// m2-plan 2.1 (3), 3.21 (S5a and S5, 2026-10-06): while another VT is shown, its compositor
/// probes the connectors, and the device then lists other modes of the same monitors. The
/// activation reads them, and the heads follow them as they are: they keep their outputs,
/// and so the outputs' globals (no client sees an output go and come back), and the census
/// is as at the pause. The globals of heads let go linger as long as in a session (5 s), so
/// that a head made anew would show in the census.
#[test]
fn a_round_trip_whose_connectors_list_other_modes_keeps_the_outputs_and_their_globals() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let cfg_dir = dir.path().to_str().expect("a UTF-8 path");
    let cfg = super::config(&["--config-dir", cfg_dir]);
    let journal = TtyJournal::new();
    let (mut parts, validation) =
        super::parts_on(&cfg, LIMITS, &journal, DeviceState::new(), desk());
    parts.hotplug.global_linger = hotplug::GLOBAL_LINGER;
    let mut s = Session::from_parts(&cfg, parts, journal, validation);
    s.until_no_flip_pending("the first frames are flipped");
    let mut client = s.connect();
    let driven = s.driven();
    let announced = client.announced_globals("wl_output");
    assert_eq!(announced, 2, "DP-2's and DP-4's");
    s.journal.take();

    s.pause();
    for head in desk() {
        let mut modes = head.connector.modes;
        modes.push(mode_facts(160, 120, 60_000, false));
        s.app.kms.set_modes(head.connector.id, modes);
    }
    s.udev.connectors_changed();
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    s.activate();
    s.until(&mut client, "the comparison is due", |s, _| {
        s.app.session.deadline().is_some()
    });
    let ((), log) = capture(|| {
        s.until(&mut client, "the census is compared", |s, _| {
            s.app.session.deadline().is_none()
        });
    });

    let compared = one_line(&log, "census after resume");
    assert_eq!(compared.field("changes"), Some("[]"), "{compared:?}");
    assert_eq!(
        s.driven(),
        driven,
        "the same outputs on the same heads and CRTCs"
    );
    let entries = s.journal.take();
    assert!(
        !entries
            .iter()
            .any(|e| matches!(e, TtyEntry::CreateChain { .. } | TtyEntry::CrtcOff(_))),
        "no head is made anew: {entries:?}"
    );
    assert_eq!(
        client.announced_globals("wl_output"),
        announced,
        "no output's global is made anew"
    );
    assert_eq!(s.census().count(OUTPUT_GLOBALS), 2);
    let dp4 = s.app.configured.heads().iter().find(|h| h.id == DP4);
    assert_eq!(
        dp4.map(|h| h.modes.len()),
        Some(2),
        "the heads follow the modes listed now"
    );
    s.end();
}

/// m2-plan 15.2 (O1): KMS refuses DP-4 at its first frame's modeset (the bandwidth the
/// heads share), also with implicit modifiers: DP-4 stays off and the others are driven.
/// The app still wants DP-4, and an activation tries it again.
#[test]
fn a_head_kms_refuses_at_its_first_frame_stays_off_and_an_activation_tries_it_again() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let cfg_dir = dir.path().to_str().expect("a UTF-8 path").to_owned();
    let args = ["--config-dir", cfg_dir.as_str()];
    let cfg = super::config(&args);
    let journal = crate::testkit::tty_journal::TtyJournal::new();
    let (mut parts, validation) = super::parts_on(
        &cfg,
        LIMITS,
        &journal,
        crate::testkit::tty_journal::DeviceState::new(),
        desk(),
    );
    parts.chains = super::chains_then(parts.chains, |connector, mut chain| {
        if connector == DP4.0 {
            chain.fail_next_queue(CommitFailure::Kms);
        }
        Ok(chain)
    });
    let mut s = Session::from_parts(&cfg, parts, journal, validation);

    assert_eq!(
        s.driven().keys().copied().collect::<Vec<_>>(),
        [DP2, HDMI],
        "DP-4 is off"
    );
    assert!(
        s.app.desired.get(DP4).is_some_and(|o| o.enabled),
        "the app still wants DP-4"
    );
    assert!(s.app.kms.driven().values().all(|d| d.connector != DP4.0));
    s.until_no_flip_pending("the first frames are flipped");
    s.journal.take();

    s.pause();
    s.activate();

    let tried: Vec<TtyEntry> = s
        .journal
        .take()
        .into_iter()
        .filter(|e| matches!(e, TtyEntry::CreateChain { connector, .. } if *connector == DP4.0))
        .collect();
    assert_eq!(
        tried.len(),
        3,
        "DP-4 of its prepared buffer, then one at a time with explicit and implicit modifiers"
    );
    assert_eq!(s.driven().len(), 2);
    s.until_no_flip_pending("the resume's frames are flipped");
    s.end();
}

/// m2-plan 3.22 (15.7, CP-M2-4..7): an activation configures the heads for what a reload
/// asked while another VT was shown (DP-4 in another mode), KMS refuses the new mode, and the
/// rollback to the old one too. DP-4 is off, and what the heads show says so, as after a
/// refused change; and the app still wants DP-4 in the new mode, so a later configuration
/// tries it again.
#[test]
fn a_head_the_activation_could_not_drive_again_is_shown_off() {
    let _slot = GpuSlot::acquire();
    let dir = tempfile::tempdir().expect("a directory");
    let outputs = |dp4_mode: &str| {
        format!(
            "[[output]]\nmatch = {{ connector = \"HDMI-A-2\" }}\nenabled = false\n\n\
             [[output]]\nmatch = {{ connector = \"DP-4\" }}\nposition = [400, 0]\n{dp4_mode}"
        )
    };
    std::fs::write(dir.path().join("outputs.toml"), outputs("")).expect("written");
    let mut heads = desk();
    heads[2]
        .connector
        .modes
        .push(mode_facts(640, 480, 60_000, false));
    let cfg_dir = dir.path().to_str().expect("a UTF-8 path");
    let mut s = Session::start_heads(&["--config-dir", cfg_dir], LIMITS, heads);
    s.until_no_flip_pending("the first frames are flipped");
    assert!(s.driven().contains_key(&DP4));

    s.pause();
    std::fs::write(
        dir.path().join("outputs.toml"),
        outputs("mode = \"640x480\"\n"),
    )
    .expect("written");
    s.app.reload_outputs();
    s.app.kms.refuse_chains(DP4.0, ScanoutModifiers::Explicit);
    s.app.kms.refuse_chains(DP4.0, ScanoutModifiers::Implicit);
    // The configuration's TEST passes; KMS refuses the chain of its prepared buffer too
    // (m5a-plan X2).
    s.app.kms.refuse_prepared_chains(DP4.0);
    s.activate();

    assert!(!s.driven().contains_key(&DP4), "DP-4 is off");
    assert!(
        s.app.shown.get(DP4).is_some_and(|o| !o.enabled),
        "shown off: {:?}",
        s.app.shown.get(DP4)
    );
    assert!(
        s.app
            .desired
            .get(DP4)
            .is_some_and(|o| o.enabled && o.mode.size.w() == 640),
        "still wanted in the new mode"
    );
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

/// The backend turns a head off and on through the configurator: its output goes from the
/// state (and its census count), and comes back as a new output whose first frame is a
/// modeset; a step the configurator refuses changes nothing.
#[test]
fn the_backend_turns_heads_off_and_on_through_the_configurator() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let dp4_output = s.driven()[&DP4].0;
    let dp4_mode = Mode {
        size: koke_geom::Size::new(320, 240).expect("a size"),
        refresh_mhz: 60_000,
    };

    let refused = s.app.configure_outputs(
        ConfigureMode::Test,
        &[KmsStep::Enable {
            head: HeadId(9),
            mode: dp4_mode,
        }],
    );
    s.app
        .configure_outputs(ConfigureMode::Apply, &[KmsStep::Disable(DP4)])
        .expect("DP-4 turned off");

    assert!(
        matches!(
            refused,
            Err(ControlError::Configure(ConfigureError::UnknownHead(
                HeadId(9)
            )))
        ),
        "{refused:?}"
    );
    assert_eq!(s.driven().keys().copied().collect::<Vec<_>>(), [DP2]);
    assert!(s.app.runtime.state().output_frame(dp4_output).is_none());
    assert_eq!(s.census().count(TTY_OUTPUTS), 1);
    assert!(s.journal.take().contains(&TtyEntry::CrtcOff(CRTCS[2])));

    s.app
        .configure_outputs(
            ConfigureMode::Apply,
            &[KmsStep::Enable {
                head: DP4,
                mode: dp4_mode,
            }],
        )
        .expect("DP-4 turned on");

    let back = s.driven()[&DP4].0;
    assert_ne!(back, dp4_output, "a new output");
    assert_eq!(
        s.layout(back),
        (400, 0, 1.0, 320, 240),
        "where it is wanted"
    );
    assert!(
        s.journal
            .take()
            .contains(&TtyEntry::Queue { modeset: true })
    );
    assert_eq!(s.census().count(TTY_OUTPUTS), 2);
    s.until_no_flip_pending("DP-4's first frame is flipped");
    s.end();
}

/// CP-M2-2/3 (its open issue 1), with O2b and O4 changing heads at run time: a head let go
/// with its flip pending and driven again on the same CRTC takes no vblank of the chain
/// before it. DP-4 is let go while its first frame's flip is pending; the late event of
/// that chain (stamped before the new chain was adopted) is ignored, and the new chain's
/// first frame is flipped at its own vblank. (Since 2026-11-26, judgment-log 143.5, only a
/// CRTC owed such a late event drops a vblank by its stamp.)
#[test]
fn a_late_vblank_of_a_chain_let_go_with_its_flip_pending_is_not_the_new_chains() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.auto_flip = false;
    assert!(
        s.flip_pending_of(DP4),
        "DP-4's first frame, queued by the start"
    );
    let before = s.monotonic_vblank_time();

    s.turn_dp4_off_and_on();
    s.until_drawn(DP4);
    s.deliver_vblank_on(CRTCS[2], before);

    assert!(
        s.flip_pending_of(DP4),
        "the late event is not the new chain's"
    );
    let now = s.monotonic_vblank_time();
    s.deliver_vblank_on(CRTCS[2], now);
    assert!(!s.flip_pending_of(DP4), "the new chain's own vblank");
    s.auto_flip = true;
    s.until_no_flip_pending("DP-2's first frame is flipped");
    s.end();
}

/// The AMD machine (judgment-log 143.5): a head let go with no flip pending owes its CRTC no
/// late event, so the chain that drives it next takes its first vblank whatever its stamp:
/// one stamped before the adoption (a driver may stamp the first event of a CRTC it lit
/// again with a time from before) flips DP-4's first frame.
#[test]
fn a_head_let_go_without_a_flip_pending_takes_a_vblank_stamped_before_its_adoption() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let before = s.monotonic_vblank_time();
    s.auto_flip = false;

    s.turn_dp4_off_and_on();
    s.until_drawn(DP4);
    s.deliver_vblank_on(CRTCS[2], before);

    assert!(!s.flip_pending_of(DP4), "DP-4's first frame is flipped");
    s.auto_flip = true;
    s.end();
}

/// The late event a chain let go with its flip pending owes comes while no head drives the
/// CRTC: it is paid then (judgment-log 143.5). DP-4 driven again later takes its first
/// vblank, which comes without a time (the AMD machine's).
#[test]
fn a_late_event_that_comes_while_no_head_drives_the_crtc_is_paid_then() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.auto_flip = false;
    assert!(
        s.flip_pending_of(DP4),
        "DP-4's first frame, queued by the start"
    );
    let before = s.monotonic_vblank_time();

    s.app
        .configure_outputs(ConfigureMode::Apply, &[KmsStep::Disable(DP4)])
        .expect("DP-4 turned off");
    s.deliver_vblank_on(CRTCS[2], before);
    for _ in 0..5 {
        s.iterate(None);
    }
    s.turn_dp4_on();
    s.until_drawn(DP4);
    s.deliver_vblank_on(CRTCS[2], NO_TIME);

    assert!(!s.flip_pending_of(DP4), "DP-4's first frame is flipped");
    s.auto_flip = true;
    s.until_no_flip_pending("DP-2's first frame is flipped");
    s.end();
}

/// Two chains let go on DP-4's CRTC with their flips pending owe two late events, which come
/// before the third chain's own, all without times (as the AMD machine's modesets send them):
/// the third chain's first frame is flipped by the third event, not by the second
/// (judgment-log 143.5).
#[test]
fn two_chains_let_go_with_their_flips_pending_owe_two_late_events() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.auto_flip = false;
    assert!(
        s.flip_pending_of(DP4),
        "DP-4's first frame, queued by the start"
    );

    s.turn_dp4_off_and_on();
    s.turn_dp4_off_and_on();
    s.until_drawn(DP4);
    s.deliver_vblank_on(CRTCS[2], NO_TIME);
    assert!(s.flip_pending_of(DP4), "the first chain's late event");
    s.deliver_vblank_on(CRTCS[2], NO_TIME);
    assert!(s.flip_pending_of(DP4), "the second chain's late event");
    s.deliver_vblank_on(CRTCS[2], NO_TIME);

    assert!(!s.flip_pending_of(DP4), "the third chain's own event");
    s.auto_flip = true;
    s.until_no_flip_pending("DP-2's first frame is flipped");
    s.end();
}

/// The residue judgment-log 143.5 accepts: a late event the kernel never sends (its flip
/// timed out) leaves its debt, and pays it with the new chain's first event without a time.
/// DP-4's first frame then stays pending, and the session ends as at any flip lost (exit
/// code 4); the log tells of the event dropped, at INFO once and in the ERROR.
#[test]
fn an_owed_late_event_that_never_comes_ends_the_session_as_a_lost_flip_and_says_so() {
    let _slot = GpuSlot::acquire();
    let limits = koke_timing::FlipLimits {
        late: Duration::from_millis(100),
        lost: Duration::from_millis(300),
    };
    let dir = with_outputs_toml();
    let config = dir.path().to_str().expect("a UTF-8 path");
    let mut s = Session::start_heads(&["--config-dir", config], limits, desk());
    s.auto_flip = false;
    assert!(
        s.flip_pending_of(DP4),
        "DP-4's first frame, queued by the start"
    );

    s.turn_dp4_off_and_on();
    s.until_drawn(DP4);
    let ((), log) = capture(|| {
        s.deliver_vblank_on(CRTCS[2], NO_TIME);
        s.until_app("the session ends", |s| {
            s.flip_once_drawn(DP2);
            s.app.stop.is_stopping()
        });
    });

    let dropped = one_line(
        &log,
        "a late vblank of the chain that drove the CRTC before",
    );
    assert_eq!(dropped.level, Level::INFO);
    assert_eq!(dropped.field("connector"), Some("DP-4"));
    assert_eq!(dropped.field("crtc"), Some(CRTCS[2].to_string().as_str()));
    assert_eq!(dropped.field("stamp"), Some("none"));
    assert_eq!(dropped.field("owed"), Some("0"));
    let late = one_line(&log, "flip pending for 100ms");
    assert_eq!(late.field("late_dropped"), Some("1"));
    let lost = one_line(&log, "a flip did not complete within 300ms");
    assert_eq!(lost.level, Level::ERROR);
    assert_eq!(lost.field("late_dropped"), Some("1"));
    assert_eq!(
        s.exit(false, ValidationMode::On).expect("no fatal error"),
        ExitStatus::PresentFailed
    );
}

/// Each head's frames time what that head shows (B4 with F2 and F3): a window on DP-4 has
/// its presentation feedback presented at DP-4's vblank, with that vblank's time and
/// sequence and DP-4 synced, not at DP-2's; and its fifo barriers clear at DP-4's flips.
#[test]
fn each_head_presents_and_releases_the_commits_it_shows() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let mut client = s.connect();
    let toplevel = client.create_toplevel().expect("a toplevel");
    s.until(&mut client, "the toplevel is configured", |_, c| {
        c.is_configured(toplevel)
    });
    client
        .ack_configure_and_attach_shm(toplevel, ShmContents::Zero)
        .expect("the buffer commit");
    s.until(&mut client, "the window is mapped", |s, _| {
        !s.app.runtime.state().windows().world().windows.is_empty()
    });
    let state = s.app.runtime.state_mut();
    let world = state.windows().world();
    let window = &world.windows[0];
    let on_dp4 = Rect::new(Point::new(420.0, 20.0), window.rect.size()).expect("a frame");
    state.apply_effect(Effect::Wm(WmOp::Place(window.id, on_dp4)));
    s.until_no_flip_pending("the move is flipped");

    s.auto_flip = false;
    let feedback = client
        .request_presentation_feedback(toplevel)
        .expect("a feedback");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    s.until(&mut client, "DP-4's frame is drawn", |s, _| {
        let completed = s.app.runtime.completed().expect("the GPU");
        let dp4 = s.app.heads.get_mut(DP4).expect("DP-4");
        let presenter = dp4.output.presenter_mut();
        presenter.flip_pending()
            && presenter
                .last_queued()
                .is_some_and(|q| q.frame.gpu_work.is_none_or(|p| completed >= p))
    });
    let dp2_flip = s
        .app
        .heads
        .get_mut(DP2)
        .expect("DP-2")
        .output
        .presenter_mut()
        .flip_pending();
    if dp2_flip {
        s.until_app("DP-2's frame is done", |s| {
            let completed = s.app.runtime.completed().expect("the GPU");
            let dp2 = s.app.heads.get_mut(DP2).expect("DP-2");
            let queued = dp2.output.presenter_mut().last_queued();
            queued.is_some_and(|q| q.frame.gpu_work.is_none_or(|p| completed >= p))
        });
        let now = s.monotonic_vblank_time();
        s.deliver_vblank_on(dp2::CRTC, now);
        for _ in 0..5 {
            s.iterate(Some(&mut client));
        }
    }
    assert_eq!(
        client.feedback_event(feedback),
        None,
        "not at DP-2's vblank"
    );

    let seq = s.vblank_seq;
    let time = MonotonicClock.now().since_origin();
    s.deliver_vblank_on(CRTCS[2], DrmEventTime::Monotonic(time));
    s.until(&mut client, "the feedback is told", |_, c| {
        c.feedback_event(feedback).is_some()
    });
    assert_eq!(
        client.feedback_event(feedback),
        Some(&FeedbackEvent::Presented(PresentedFeedback {
            time,
            refresh: Duration::from_nanos(16_666_666),
            seq: seq.into(),
            flags: 0b111,
            outputs: vec!["DP-4".into()],
        }))
    );

    s.auto_flip = true;
    client.create_fifo(toplevel).expect("a fifo");
    client.fifo(toplevel, true, false).expect("set a barrier");
    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    client.fifo(toplevel, true, true).expect("wait for it");
    client.request_frame(toplevel).expect("a frame request");
    s.until(&mut client, "the waiting commit applies", |_, c| {
        c.frames_done(toplevel) == 1
    });
    s.end();
}

/// Layer surfaces live on their heads (B4 with D1): a panel the client put on DP-4 is drawn
/// there and nowhere else, and when the backend turns DP-4 off the panel is closed (its
/// client named the output), while a panel on DP-2 stays.
#[test]
fn a_heads_layer_surfaces_go_with_it() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    let driven = s.driven();
    let (dp2_output, dp4_output) = (driven[&DP2].0, driven[&DP4].0);
    let mut shell = s.connect();
    let mut panel_on = |s: &mut Session, output: &str| {
        let panel = shell
            .create_layer_surface(&LayerSpec::top_panel(Layer::Top, 20).on(output))
            .expect("a panel");
        s.until(&mut shell, "the panel is configured", |_, c| {
            c.is_layer_configured(panel)
        });
        shell.ack_layer_and_attach(panel).expect("a drawn panel");
        s.until(&mut shell, "the panel is on its output", |_, c| {
            c.layer_output_names(panel) == [output]
        });
        panel
    };
    let on_dp2 = panel_on(&mut s, "DP-2");
    let on_dp4 = panel_on(&mut s, "DP-4");
    let state = s.app.runtime.state_mut();
    assert_eq!(state.scene_for(dp2_output).layers.len(), 1);
    assert_eq!(state.scene_for(dp4_output).layers.len(), 1);

    s.app
        .configure_outputs(ConfigureMode::Apply, &[KmsStep::Disable(DP4)])
        .expect("DP-4 turned off");
    s.until(&mut shell, "DP-4's panel is closed", |_, c| {
        c.is_layer_closed(on_dp4)
    });
    assert!(!shell.is_layer_closed(on_dp2));
    assert_eq!(shell.layer_output_names(on_dp2), ["DP-2"]);
    assert_eq!(
        s.app.runtime.state_mut().scene_for(dp2_output).layers.len(),
        1
    );
    s.until_no_flip_pending("the change is flipped");
    s.end();
}

/// m6-s11 2's s11-cursor (WS): the log tells each head's cursor path as its queued frames
/// take it: a cursor of the policy's that replaces the plain one is composited on the head
/// under the pointer (DP-2) alone, never on DP-4 away from it; once it is forgotten, DP-2
/// shows the plain cursor otherwise again.
#[test]
fn the_log_tells_the_head_under_a_replacement_compositing_it_alone() {
    use crate::app::cursor::declared::{CursorDeclaration, CursorForm, CursorId, CursorScope};
    use crate::app::cursor::look::Look;
    use crate::app::policy::images::ImageKey;
    const TOLD: &str = "the output's cursor path changed";
    const REPLACED: &str = "composited:Decorated";
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let ((), log) = capture(|| {
        let mut s = on_desk(dir.path(), &[]);
        s.until_no_flip_pending("the first frames are flipped");
        s.app
            .runtime
            .state_mut()
            .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
        let dp2_output = s.driven()[&DP2].0;
        let queued = |s: &mut Session| {
            let h = s.app.heads.get_mut(DP2).expect("DP-2");
            h.output
                .presenter_mut()
                .chain_mut()
                .inner_mut()
                .queued()
                .len()
        };
        let move_to = |s: &mut Session, x: f64, what: &str| {
            let before = queued(s);
            s.app.on_input(InputEvent::PointerMotionAbsolute {
                output: dp2_output,
                at: Point::new(x, 100.0),
                time_us: 1_000,
            });
            s.until_app(what, |s| queued(s) > before);
            s.until_no_flip_pending(what);
        };
        move_to(&mut s, 100.0, "DP-2 draws the plain cursor");
        let rgba = vec![200; 16 * 16 * 4];
        let image = koke_policy::contract::DeclareImage {
            key: ImageKey::of(16, 16, 120, &rgba).as_bytes().to_vec(),
            width: 16,
            height: 16,
            scale120: 120,
            rgba,
        };
        let key = ImageKey::from_wire(&image.key).expect("a key");
        let state = s.app.runtime.state_mut();
        state.restore_policy_images([image]);
        state
            .declare_policy_cursor(CursorDeclaration {
                id: CursorId(1),
                look: Look::Image(key),
                hotspot: koke_policy::contract::Point { x: 8.0, y: 8.0 },
                scope: CursorScope::Everywhere,
                form: CursorForm::Replace,
                brightness: 1.0,
                live: None,
            })
            .expect("declared");
        move_to(&mut s, 110.0, "DP-2 draws the replacement");
        s.app.runtime.state_mut().forget_policy_cursor(CursorId(1));
        move_to(&mut s, 120.0, "DP-2 draws the plain cursor again");
        s.end();
    });
    let paths = |output: &str| -> Vec<String> {
        log.lines(TOLD)
            .iter()
            .filter(|e| e.field("output") == Some(output))
            .filter_map(|e| e.field("cursor").map(str::to_owned))
            .collect()
    };
    let dp2 = paths("DP-2");
    let replaced = dp2.iter().position(|p| p == REPLACED);
    assert!(
        replaced.is_some_and(|i| i > 0 && dp2[i + 1..].iter().any(|p| p != REPLACED)),
        "DP-2: the plain cursor, composited for the replacement, then otherwise: {dp2:?}"
    );
    let dp4 = paths("DP-4");
    assert!(
        !dp4.iter().any(|p| p == REPLACED),
        "DP-4 never composites it: {dp4:?}"
    );
}

/// The cursor at the seam of two heads shows on both (B3 with B4): a pointer move to DP-2's
/// edge draws a frame on each head, and each head's scene has the cursor.
#[test]
fn a_cursor_at_the_seam_is_drawn_on_both_heads() {
    let _slot = GpuSlot::acquire();
    let dir = with_outputs_toml();
    let mut s = on_desk(dir.path(), &[]);
    s.until_no_flip_pending("the first frames are flipped");
    s.app
        .runtime
        .state_mut()
        .use_cursor_images(Box::new(FakeCursorTheme::with(&["default"])), 24);
    let driven = s.driven();
    let (dp2_output, dp4_output) = (driven[&DP2].0, driven[&DP4].0);
    let queued = |s: &mut Session, head: HeadId| {
        let h = s.app.heads.get_mut(head).expect("the head");
        h.output
            .presenter_mut()
            .chain_mut()
            .inner_mut()
            .queued()
            .len()
    };
    let before = [queued(&mut s, DP2), queued(&mut s, DP4)];

    s.app.on_input(InputEvent::PointerMotionAbsolute {
        output: dp2_output,
        at: Point::new(398.0, 100.0),
        time_us: 1_000,
    });
    s.until_app("both heads draw a frame", |s| {
        queued(s, DP2) > before[0] && queued(s, DP4) > before[1]
    });

    let state = s.app.runtime.state_mut();
    assert!(state.scene_for(dp2_output).cursor.is_some(), "on DP-2");
    assert!(state.scene_for(dp4_output).cursor.is_some(), "on DP-4");
    s.until_no_flip_pending("the frames are flipped");
    s.end();
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! VRR in the TTY loop (m5a-plan V2, V3): a head that can run at a variable refresh takes the
//! value its policy wants (`app::vrr`, stepped at the end of each loop iteration) with a page
//! flip of its own (no modeset); a VT round trip forbids it while the session is away, the
//! activation's modeset carries the value wanted then, and the policy enters again after the
//! cooldown; a head that cannot makes no try. The policy's asks come from a fullscreen window
//! and from the monitor's mode (`kokectl output vrr`, through the change of an output); a
//! monitor that needs a modeset to switch runs as always.

use std::time::Duration;

use koke_gpu::testing::GpuSlot;
use koke_time::Clock as _;

use super::{LIMITS, MODE, Session, since, test_head};
use crate::app::clock::MonotonicClock;
use crate::app::control::BackendControl as _;
use crate::app::output_change::{
    HeadMode, HeadSettings, HeadWanted, HeadsBackend as _, HeadsChangeOutcome, OutputChange,
};
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::tty::kms_order::{Admission, KmsOp};
use crate::app::tty::outputs::HeadFacts;
use crate::app::vrr::VrrReason;
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeSource};
use crate::output::configure::{HeadId, Mode, Power};
use crate::output::vrr::{VrrDebounce, VrrMode, VrrTry};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_tty::mode_facts;
use crate::testkit::tty_journal::TtyEntry;

const DP2: HeadId = HeadId(dp2::CONNECTOR);

/// The head of the sessions, vrr_capable with DP-2's range (48-160 Hz) at 60 Hz.
fn vrr_head() -> HeadFacts {
    let mut facts = test_head(MODE).with_vrr_capable(Some(true));
    facts.vrr_range = Ok(Some(VrrRange {
        min_hz: 48,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    }));
    facts
}

/// kokectl's `output DP-2 vrr MODE`.
pub(super) fn vrr_mode(mode: VrrMode) -> OutputChange {
    OutputChange {
        output: "DP-2".into(),
        settings: OutputSettings {
            vrr: Some(mode),
            ..OutputSettings::default()
        },
        save: false,
    }
}

impl Session {
    /// The VRR tries and the commits since the journal was last taken.
    fn vrr_entries(&self) -> Vec<TtyEntry> {
        self.journal
            .take()
            .into_iter()
            .filter(|e| matches!(e, TtyEntry::TryVrr { .. } | TtyEntry::Queue { .. }))
            .collect()
    }

    /// Iterates until the one head's CRTC runs at VRR `on` with no flip pending.
    fn until_vrr(&mut self, on: bool) {
        self.until_app("the CRTC's VRR changes", |s| {
            s.chain().vrr_enabled() == on && !s.flip_pending()
        });
    }
}

#[test]
fn vrr_wanted_of_a_capable_head_rides_on_a_page_flip_and_comes_back_after_a_vt_round_trip() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head()]);
    s.first_frame();
    s.journal.take();

    s.app
        .change_output(&vrr_mode(VrrMode::Always))
        .expect("the mode changed");
    s.until_vrr(true);
    assert_eq!(
        s.vrr_entries(),
        [
            TtyEntry::TryVrr {
                on: true,
                outcome: Some(VrrTry::Prepared)
            },
            TtyEntry::Queue { modeset: false },
        ],
        "a page flip of its own carries it"
    );
    assert_eq!(s.head().output.presenter_mut().vrr().applied, Some(true));
    let report = s.app.vrr_report(DP2).expect("a report");
    assert_eq!(
        (report.mode, report.wanted, report.applied, report.engaged),
        (VrrMode::Always, true, Some(true), Some(VrrReason::Always))
    );
    assert_eq!(report.range.as_deref(), Some("48-160 Hz from edid-1.4"));

    s.pause();
    for _ in 0..3 {
        s.iterate(None);
    }
    assert!(
        !s.app.vrr_report(DP2).expect("a report").wanted,
        "forbidden while the session is away"
    );
    let queued = s.queued();
    s.activate();
    s.until_app("the activation's frame is flipped", |s| {
        s.queued() > queued && !s.flip_pending()
    });
    assert!(
        !s.chain().vrr_enabled(),
        "the activation's modeset carries the value wanted then"
    );
    assert!(
        !s.vrr_entries().iter().any(|e| matches!(
            e,
            TtyEntry::TryVrr {
                outcome: Some(VrrTry::Prepared),
                ..
            }
        )),
        "no try within the cooldown"
    );
    s.until_vrr(true);

    s.app
        .change_output(&vrr_mode(VrrMode::Off))
        .expect("the mode changed");
    s.until_vrr(false);
    assert_eq!(s.head().output.presenter_mut().vrr().applied, Some(false));
}

#[test]
fn a_head_that_cannot_vary_its_refresh_makes_no_try() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start(&[]);
    s.first_frame();

    s.app
        .change_output(&vrr_mode(VrrMode::Always))
        .expect("the mode changed");
    for _ in 0..5 {
        s.iterate(None);
    }

    assert!(
        !s.journal
            .entries()
            .iter()
            .any(|e| matches!(e, TtyEntry::TryVrr { .. })),
        "{:?}",
        s.journal.entries()
    );
    assert!(!s.chain().vrr_enabled());
    let report = s.app.vrr_report(DP2).expect("a report");
    assert_eq!(report.unsupported.as_deref(), Some("not vrr_capable"));
    assert!(!report.wanted);
}

/// m5a-plan V3's L2 in the loop: a fullscreen window enters VRR on its head at once, and its
/// end leaves it 500 ms later.
#[test]
fn a_fullscreen_window_enters_vrr_and_its_end_leaves_it_500_ms_later() {
    fullscreen_cycle(vrr_head());
}

#[test]
fn hdmi_forum_vrr_at_143969_mhz_follows_fullscreen() {
    let mut head = super::test_head_at(MODE, 143_969).with_vrr_capable(Some(true));
    head.vrr_range = Ok(Some(VrrRange {
        min_hz: 48,
        max_hz: 144,
        source: VrrRangeSource::HdmiForum,
    }));
    fullscreen_cycle(head);
}

fn fullscreen_cycle(head: HeadFacts) {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![head]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    assert!(!s.chain().vrr_enabled(), "a normal window");

    client.set_fullscreen(toplevel).expect("a request");
    s.until(&mut client, "VRR is applied", |s, _| {
        s.chain().vrr_enabled() && !s.flip_pending()
    });
    assert_eq!(
        s.app.vrr_report(DP2).expect("a report").engaged,
        Some(VrrReason::Fullscreen)
    );

    client.unset_fullscreen(toplevel).expect("a request");
    let left = MonotonicClock.now();
    s.until(&mut client, "VRR is let go", |s, _| {
        !s.chain().vrr_enabled() && !s.flip_pending()
    });
    let waited = since(left);
    assert!(
        waited >= Duration::from_millis(500),
        "after the debounce: {waited:?}"
    );
}

/// m5a-plan 12 の 4: a monitor that needs a modeset to switch VRR runs as always, without
/// the forbids: no try is made again, and the next modeset (here DPMS's) carries it on.
#[test]
fn a_monitor_that_needs_a_modeset_runs_as_always() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head()]);
    s.first_frame();
    s.chain().set_vrr_needs_modeset(true);
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    client.set_fullscreen(toplevel).expect("a request");
    s.until(&mut client, "the try is refused", |s, _| {
        s.app.vrr_report(DP2).is_some_and(|r| r.needs_modeset)
    });
    client.unset_fullscreen(toplevel).expect("a request");
    s.run_for(Duration::from_millis(700));

    let report = s.app.vrr_report(DP2).expect("a report");
    assert!(report.wanted, "still wanted without the fullscreen window");
    assert_eq!(report.engaged, Some(VrrReason::Always));
    assert!(!s.chain().vrr_enabled(), "the refused try changed nothing");

    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.run_for(Duration::from_millis(100));
    assert!(
        s.app.vrr_report(DP2).expect("a report").wanted,
        "the head powered off does not forbid it"
    );
    let queued = s.queued();
    s.app.set_power(DP2, Power::On).expect("powered on");
    s.until(&mut client, "the head is on", |s, _| {
        s.queued() > queued && !s.flip_pending()
    });
    assert!(
        s.chain().vrr_enabled(),
        "the modeset that lit it carried it"
    );
    let tries = s
        .journal
        .entries()
        .iter()
        .filter(|e| matches!(e, TtyEntry::TryVrr { .. }))
        .count();
    assert_eq!(tries, 1, "{:?}", s.journal.entries());
}

/// A VT round trip longer than the cooldown of the exit it made: the policy enters again
/// before the activation's frame is drawn, and the activation's modeset carries VRR on
/// (no try prepares it; a shorter round trip carries it off: the first test).
#[test]
fn after_a_vt_round_trip_past_the_cooldown_the_activations_modeset_carries_vrr() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head()]);
    s.first_frame();
    s.app
        .change_output(&vrr_mode(VrrMode::Always))
        .expect("the mode changed");
    s.until_vrr(true);

    s.pause();
    s.run_for(VrrDebounce::COOLDOWN + Duration::from_millis(100));
    assert!(
        !s.app.vrr_report(DP2).expect("a report").wanted,
        "forbidden while the session is away"
    );
    s.journal.take();
    let queued = s.queued();
    s.activate();
    s.until_app("the activation's frame is flipped", |s| {
        s.queued() > queued && !s.flip_pending()
    });
    assert!(
        s.chain().vrr_enabled(),
        "the activation's modeset carries it"
    );
    let entries = s.vrr_entries();
    assert!(
        entries.contains(&TtyEntry::Queue { modeset: true })
            && !entries.iter().any(|e| matches!(
                e,
                TtyEntry::TryVrr {
                    outcome: Some(VrrTry::Prepared),
                    ..
                }
            )),
        "no try prepared it: {entries:?}"
    );
}

/// A mode change lets the head's chain go and lights its CRTC again with a new one: the
/// device's order still waits for the new chain's first flip, so that no VRR try touches
/// the CRTC before it (m5a-plan 4.11).
#[test]
fn a_mode_change_leaves_the_new_chains_first_flip_pending_in_the_kms_order() {
    let _slot = GpuSlot::acquire();
    let mut head = vrr_head();
    head.connector
        .modes
        .push(mode_facts(320, 240, 75_000, false));
    let mut s = Session::start_heads(&[], LIMITS, vec![head]);
    s.first_frame();
    s.until_no_flip_pending("the first frame is flipped");
    let crtc = s.head().crtc;

    let change = OutputChange {
        output: "DP-2".into(),
        settings: OutputSettings {
            mode: Some(ModeSpec {
                width: 320,
                height: 240,
                refresh_mhz: Some(75_000),
            }),
            ..OutputSettings::default()
        },
        save: false,
    };
    s.app.change_output(&change).expect("the mode changed");

    assert!(
        s.flip_pending(),
        "the new mode's first frame waits for its flip"
    );
    assert_eq!(s.head().crtc, crtc, "on the same CRTC");
    assert_eq!(
        s.app.kms_order.request(KmsOp::Present { crtc }),
        Admission::FlipPending
    );
    s.until_no_flip_pending("the new mode's first frame is flipped");
    assert_eq!(
        s.app.kms_order.request(KmsOp::Present { crtc }),
        Admission::Run
    );
}

/// CP-M6-2 E1-3: an output-management change asks VRR off of a head running it whose monitor
/// switches VRR only with a modeset, in another mode: the change's TEST and the head's first
/// modeset in the new mode carry VRR off (the candidate's), and the head runs without it. A
/// test of the change TESTs the same and asks nothing of the head's VRR.
#[test]
fn a_heads_change_carries_the_vrr_it_asks_into_its_test_and_first_modeset() {
    let _slot = GpuSlot::acquire();
    let mut head = vrr_head();
    head.connector
        .modes
        .push(mode_facts(320, 240, 75_000, false));
    let mut s = Session::start_heads(&[], LIMITS, vec![head]);
    s.first_frame();
    s.chain().set_vrr_needs_modeset(true);
    s.app
        .change_output(&vrr_mode(VrrMode::Always))
        .expect("the mode changed");
    s.until_app("the try is refused", |s| {
        s.app.vrr_report(DP2).is_some_and(|r| r.needs_modeset)
    });
    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.run_for(Duration::from_millis(100));
    let queued = s.queued();
    s.app.set_power(DP2, Power::On).expect("powered on");
    s.until_app("the head is on", |s| {
        s.queued() > queued && !s.flip_pending()
    });
    assert!(s.chain().vrr_enabled(), "DPMS's modeset carried VRR on");
    let crtc = s.head().crtc;
    let off_at_75 = HeadWanted::Enabled(HeadSettings {
        mode: Some(HeadMode::Listed(Mode {
            size: koke_geom::Size::new(320, 240).expect("a size"),
            refresh_mhz: 75_000,
        })),
        adaptive_sync: Some(false),
        ..HeadSettings::default()
    });
    let change = s.heads_change(&[(DP2, off_at_75)]);

    s.app.test_heads(&change).expect("KMS takes it");
    assert_eq!(s.app.kms.tested_vrr(), [(crtc, false)], "the test's TEST");
    assert!(
        s.app.vrr_report(DP2).expect("a report").wanted,
        "the test asks nothing of the head's VRR"
    );

    let outcome = s.app.change_heads(&change);
    assert!(
        matches!(outcome, HeadsChangeOutcome::Applied),
        "{outcome:?}"
    );
    assert_eq!(s.app.kms.tested_vrr(), [(crtc, false)], "the change's TEST");
    assert_eq!(
        s.app.kms.vrr_enabled(crtc),
        Some(false),
        "the first modeset in 75 Hz"
    );
    s.until_no_flip_pending("the new mode's first frame is flipped");
    assert!(!s.chain().vrr_enabled());
    s.run_for(Duration::from_millis(100));
    let report = s.app.vrr_report(DP2).expect("a report");
    assert_eq!((report.mode, report.wanted), (VrrMode::Off, false));
    assert!(!s.chain().vrr_enabled());
}

/// J-4050 (CP-M6-3): kokectl's change of a monitor's VRR mode with its mode (`output DP-2 mode
/// 320x240@75 vrr off`), of a head running VRR whose monitor switches it only with a modeset,
/// carries the VRR it asks as an output-management change does: `output test` of it TESTs VRR
/// off and asks nothing of the head, the change's TEST and its first modeset in 75 Hz carry VRR
/// off, and the head runs without it.
#[test]
fn kokectls_vrr_and_mode_change_carries_the_vrr_it_asks_into_its_test_and_first_modeset() {
    let _slot = GpuSlot::acquire();
    let mut head = vrr_head();
    head.connector
        .modes
        .push(mode_facts(320, 240, 75_000, false));
    let mut s = Session::start_heads(&[], LIMITS, vec![head]);
    s.first_frame();
    s.chain().set_vrr_needs_modeset(true);
    s.app
        .change_output(&vrr_mode(VrrMode::Always))
        .expect("the mode changed");
    s.until_app("the try is refused", |s| {
        s.app.vrr_report(DP2).is_some_and(|r| r.needs_modeset)
    });
    s.app.set_power(DP2, Power::Off).expect("powered off");
    s.run_for(Duration::from_millis(100));
    let queued = s.queued();
    s.app.set_power(DP2, Power::On).expect("powered on");
    s.until_app("the head is on", |s| {
        s.queued() > queued && !s.flip_pending()
    });
    assert!(s.chain().vrr_enabled(), "DPMS's modeset carried VRR on");
    let crtc = s.head().crtc;
    let change = OutputChange {
        output: "DP-2".into(),
        settings: OutputSettings {
            mode: Some(ModeSpec {
                width: 320,
                height: 240,
                refresh_mhz: Some(75_000),
            }),
            vrr: Some(VrrMode::Off),
            ..OutputSettings::default()
        },
        save: false,
    };

    s.app
        .test_outputs(std::slice::from_ref(&change))
        .expect("KMS takes it");
    assert_eq!(s.app.kms.tested_vrr(), [(crtc, false)], "the test's TEST");
    assert!(
        s.app.vrr_report(DP2).expect("a report").wanted,
        "the test asks nothing of the head's VRR"
    );

    s.app
        .change_output(&change)
        .expect("the mode and VRR changed");
    assert_eq!(s.app.kms.tested_vrr(), [(crtc, false)], "the change's TEST");
    assert_eq!(
        s.app.kms.vrr_enabled(crtc),
        Some(false),
        "the first modeset in 75 Hz"
    );
    s.until_no_flip_pending("the new mode's first frame is flipped");
    assert!(!s.chain().vrr_enabled());
    s.run_for(Duration::from_millis(100));
    let report = s.app.vrr_report(DP2).expect("a report");
    assert_eq!((report.mode, report.wanted), (VrrMode::Off, false));
    assert!(!s.chain().vrr_enabled());
}

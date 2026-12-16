// SPDX-License-Identifier: GPL-3.0-or-later
//! The device's KMS order in the TTY loop (m5a-plan 4.11, X1): a configuration of the
//! outputs takes the device's turn and moves its generation on only when it changes the
//! heads' modes; what the order hands back after a turn runs in the order asked.

use koke_geom::Scale120;
use koke_gpu::testing::GpuSlot;

use super::{LIMITS, MODE, Session, test_head};
use crate::app::output_change::OutputChange;
use crate::app::profiles::{ModeSpec, OutputSettings};
use crate::app::tty::kms_order::{Admission, KmsOp};
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeSource};
use crate::output::configure::HeadId;
use crate::testkit::client::ShmContents;
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_tty::mode_facts;
use crate::testkit::tty_journal::TtyEntry;

const DP2: HeadId = HeadId(dp2::CONNECTOR);

fn change(settings: OutputSettings) -> OutputChange {
    OutputChange {
        output: "DP-2".into(),
        settings,
        save: false,
    }
}

/// A mode change is applied in the configuration's turn, which ends with the generation
/// gone on (what was prepared before it is stale); a change of the scale alone touches no
/// KMS and leaves the generation as it was.
#[test]
fn only_a_configuration_that_sets_modes_moves_the_generation_on() {
    let _slot = GpuSlot::acquire();
    let mut head = test_head(MODE);
    head.connector
        .modes
        .push(mode_facts(320, 240, 75_000, false));
    let mut s = Session::start_heads(&[], LIMITS, vec![head]);
    s.first_frame();
    s.until_no_flip_pending("the first frame is flipped");
    let before = s.app.kms_order.generation();

    let scaled = change(OutputSettings {
        scale: Some(Scale120::from_f64_rounded(1.5).expect("a scale")),
        ..OutputSettings::default()
    });
    s.app.change_output(&scaled).expect("the scale changed");
    assert_eq!(
        s.app.kms_order.generation(),
        before,
        "a scale alone is no configuration of KMS"
    );

    let mode = change(OutputSettings {
        mode: Some(ModeSpec {
            width: 320,
            height: 240,
            refresh_mhz: Some(75_000),
        }),
        ..OutputSettings::default()
    });
    s.app.change_output(&mode).expect("the mode changed");
    let after = s.app.kms_order.generation();
    assert!(after > before, "{before:?} -> {after:?}");
    s.until_no_flip_pending("the new mode's first frame is flipped");
    assert_eq!(
        s.app.kms_order.generation(),
        after,
        "the turn ended with the apply"
    );
}

/// DP-2's head, vrr_capable with a range of 48-160 Hz, in the harness's mode.
fn vrr_head() -> HeadFacts {
    let mut facts = test_head(MODE).with_vrr_capable(Some(true));
    facts.vrr_range = Ok(Some(VrrRange {
        min_hz: 48,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    }));
    facts
}

/// The frames queued and the VRR tries in `entries`, in their order.
fn queues_and_tries(entries: Vec<TtyEntry>) -> Vec<TtyEntry> {
    entries
        .into_iter()
        .filter(|e| matches!(e, TtyEntry::Queue { .. } | TtyEntry::TryVrr { .. }))
        .collect()
}

/// cp-m5a-3-review E3-2: a present the order kept behind a configuration's turn that waits
/// for its flips (M6's asynchronous apply) is handed back and run as admitted: its frame is
/// queued before what was asked after it on its CRTC (here the VRR try a fullscreen window
/// asks for), which then waits for that frame's flip; it is not asked for again behind it.
#[test]
fn a_present_handed_back_is_queued_before_what_was_asked_after_it() {
    let _slot = GpuSlot::acquire();
    let mut s = Session::start_heads(&[], LIMITS, vec![vrr_head()]);
    s.first_frame();
    let mut client = s.connect();
    let toplevel = s.map_window(&mut client);
    s.settle(&mut client);
    let generation = s.app.kms_order.generation();
    assert_eq!(
        s.app.kms_order.request(KmsOp::Configure { generation }),
        Admission::Run,
        "a turn that holds the device"
    );
    s.journal.take();

    client
        .attach_shm(toplevel, ShmContents::Zero)
        .expect("a buffer commit");
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    client.set_fullscreen(toplevel).expect("a request");
    for _ in 0..3 {
        s.iterate(Some(&mut client));
    }
    let held = queues_and_tries(s.journal.take());
    assert_eq!(held, [], "the turn holds the present and the try");
    assert!(s.app.vrr_report(DP2).expect("a report").wanted);

    s.app.kms_order.configured(false);
    s.app.run_kms_order();

    let ran = queues_and_tries(s.journal.take());
    assert!(
        matches!(ran[..], [TtyEntry::Queue { .. }]),
        "the present first, the try after its flip: {ran:?}"
    );
    s.until(&mut client, "VRR is applied", |s, _| {
        s.chain().vrr_enabled() && !s.flip_pending()
    });
    s.end();
}

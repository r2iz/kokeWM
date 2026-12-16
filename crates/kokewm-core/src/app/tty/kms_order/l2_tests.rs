// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m5a-plan 4.11): the races of one device's operations, run through the order onto the
//! testkit's fakes (DP-2's scanout chain and the KMS device, sharing one journal and device
//! state), checked in the journal's order.

use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::{Rectangle, Transform};

use koke_resource::census::Census;

use super::*;
use crate::backend::tty::atomic_plan::{EndState, HeadColor, LitHead, plan};
use crate::backend::tty::color::{
    Colorspace, ConnectorColor, ConnectorColorState, HdrStaticMetadata,
};
use crate::backend::tty::kms::KmsSession;
use crate::backend::tty::output_choice::ModeFacts;
use crate::output::PlaneFlags;
use crate::output::drm::ScanoutChain;
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_scanout::FakeScanout;
use crate::testkit::fake_tty::{CRTCS, FakeKms, PRIMARY_PLANES};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

const DP2: u32 = dp2::CRTC;

/// DP-2's mode in the configurations tested.
const UHD_60: ModeFacts = ModeFacts {
    width: 3840,
    height: 2160,
    refresh_mhz: 60_000,
    preferred: true,
};

fn hdr() -> ConnectorColorState {
    ConnectorColorState {
        colorspace: Colorspace::Bt2020Rgb,
        hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(1107.1, 972.2, 0.1064)),
        max_bpc: 10,
    }
}

/// DP-2's chain and the KMS device, driven through one [`KmsOrder`] the way the app is to:
/// each operation asked of the order, run when admitted or handed back, the stale ones put
/// aside for the test to prepare again.
struct Rig {
    order: KmsOrder,
    chain: FakeScanout<MemfdAllocator>,
    kms: FakeKms,
    journal: TtyJournal,
    renderer: RecordingRenderer,
    _output: Output,
    part: Id,
    commit: CommitCounter,
    /// The color state a [`KmsOp::SwitchColor`] writes.
    color: ConnectorColorState,
    /// The operations handed back stale, oldest first.
    stale: Vec<KmsOp>,
}

impl Rig {
    /// DP-2 lit (its first frame queued and flipped), the journal empty.
    fn lit() -> Self {
        let output = Output::new(
            "kms-order-test".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokeWM".into(),
                model: "test".into(),
                serial_number: String::new(),
            },
        );
        output.change_current_state(
            Some(Mode {
                size: (64, 48).into(),
                refresh: 60_000,
            }),
            Some(Transform::Normal),
            Some(Scale::Integer(1)),
            Some((0, 0).into()),
        );
        let formats: FormatSet = [Format {
            code: Fourcc::Xrgb8888,
            modifier: Modifier::Linear,
        }]
        .into_iter()
        .collect();
        let journal = TtyJournal::new();
        let device = DeviceState::new();
        let kms = FakeKms::new(journal.clone(), device.clone(), &Census::default());
        let chain = FakeScanout::new(
            &output,
            MemfdAllocator::new(),
            formats,
            journal.clone(),
            device,
        );
        let mut rig = Self {
            order: KmsOrder::new(),
            chain,
            kms,
            journal,
            renderer: RecordingRenderer::new(),
            _output: output,
            part: Id::new(),
            commit: CommitCounter::default(),
            color: hdr(),
            stale: Vec::new(),
        };
        assert_eq!(rig.ask(KmsOp::Present { crtc: DP2 }), Admission::Run);
        rig.vblank();
        rig.journal.take();
        rig
    }

    /// Asks the order for `op` and runs it if admitted.
    fn ask(&mut self, op: KmsOp) -> Admission {
        let admission = self.order.request(op);
        if admission == Admission::Run {
            self.run(op);
        }
        admission
    }

    fn run(&mut self, op: KmsOp) {
        match op {
            KmsOp::Present { crtc } => {
                self.commit.increment();
                let part = SolidColorRenderElement::new(
                    self.part.clone(),
                    Rectangle::new((8, 8).into(), (16, 16).into()),
                    self.commit,
                    Color32F::new(1.0, 0.0, 0.0, 1.0),
                    Kind::Unspecified,
                );
                self.chain
                    .draw(&mut self.renderer, &[part], PlaneFlags::COMPOSITE)
                    .expect("a frame");
                self.chain.queue().expect("a queued frame");
                self.order.flip_queued(crtc);
            }
            KmsOp::TryVrr { on, .. } => {
                self.chain.try_vrr(on).expect("a try");
            }
            KmsOp::SwitchColor { .. } => {
                self.kms.apply(&self.color).expect("the color written");
                self.order.color_changed();
            }
            KmsOp::TurnOff { .. } => self.chain.turn_off().expect("DPMS off"),
            KmsOp::Configure { .. } => {
                let plan = self.prepared();
                let passed = self.kms.test_configuration(&plan).is_ok();
                // The apply (m5a-plan X1) is not made here: a TEST only.
                self.order.configured(false);
                assert!(passed, "the configuration passes");
            }
        }
    }

    /// DP-2 alone in 4K at 60 Hz, as a configuration's preparation plans it.
    fn prepared(&self) -> crate::backend::tty::atomic_plan::AtomicPlan {
        let head = LitHead {
            connector: dp2::CONNECTOR,
            crtc: CRTCS[0],
            primary: PRIMARY_PLANES[0],
            fb: 700,
            mode_blob: self.kms.mode_blob(UHD_60),
            size: (3840, 2160),
            color: HeadColor::SDR,
            vrr: false,
        };
        plan(
            &EndState {
                heads: vec![head],
                kept: Vec::new(),
            },
            &self.kms.snapshot(),
        )
        .expect("a plan")
    }

    /// DP-2's pending flip happens; the operations it lets run run.
    fn vblank(&mut self) {
        assert!(self.chain.flipped().expect("a flip"));
        self.order.flip_done(DP2);
        self.run_ready();
    }

    fn run_ready(&mut self) {
        while let Some(ready) = self.order.next_ready() {
            match ready {
                Ready::Run(op) => self.run(op),
                Ready::Stale(op) => self.stale.push(op),
            }
        }
    }

    /// The journal's entries since it was last taken, without the draws.
    fn calls(&self) -> Vec<TtyEntry> {
        self.journal
            .take()
            .into_iter()
            .filter(|e| !matches!(e, TtyEntry::Draw { .. }))
            .collect()
    }

    fn try_vrr(&self, on: bool) -> KmsOp {
        KmsOp::TryVrr {
            crtc: DP2,
            on,
            generation: self.order.generation(),
        }
    }

    fn configure(&self) -> KmsOp {
        KmsOp::Configure {
            generation: self.order.generation(),
        }
    }
}

const QUEUE: TtyEntry = TtyEntry::Queue { modeset: false };
const PASSED: TtyEntry = TtyEntry::TestConfiguration { refused: None };

/// A color switch and a VRR try asked together while DP-2's flip is pending: both wait for
/// the flip; the color is written first, and the try, prepared before the color changed,
/// comes back stale and is tried after it.
#[test]
fn a_color_switch_and_a_vrr_try_asked_together_run_after_the_flip_in_order() {
    let mut rig = Rig::lit();
    rig.ask(KmsOp::Present { crtc: DP2 });
    let try_on = rig.try_vrr(true);

    assert_eq!(
        rig.ask(KmsOp::SwitchColor { crtc: DP2 }),
        Admission::Deferred
    );
    assert_eq!(rig.ask(try_on), Admission::Deferred);
    assert_eq!(
        rig.calls(),
        [QUEUE],
        "nothing touches the CRTC before its flip"
    );
    rig.vblank();
    assert_eq!(rig.stale, [try_on]);
    assert_eq!(rig.ask(rig.try_vrr(true)), Admission::Run);

    assert_eq!(
        rig.calls(),
        [
            TtyEntry::Flip,
            TtyEntry::ColorApply(hdr()),
            TtyEntry::TryVrr {
                on: true,
                outcome: Some(crate::output::vrr::VrrTry::Prepared)
            },
        ]
    );
}

/// A configuration's TEST asked while a flip is pending waits for it, and the present asked
/// meanwhile waits for the TEST: no flip and no other operation between them.
#[test]
fn a_configuration_test_asked_during_a_flip_runs_after_it_before_the_next_present() {
    let mut rig = Rig::lit();
    rig.ask(KmsOp::Present { crtc: DP2 });

    assert_eq!(rig.ask(rig.configure()), Admission::Deferred);
    assert_eq!(rig.ask(KmsOp::Present { crtc: DP2 }), Admission::Deferred);
    assert_eq!(rig.calls(), [QUEUE]);
    rig.vblank();

    assert_eq!(rig.calls(), [TtyEntry::Flip, PASSED, QUEUE]);
}

/// A hotplug between a configuration's preparation and its TEST makes it stale: no TEST is
/// made of it, and the one prepared again is tested.
#[test]
fn a_hotplug_between_the_preparation_and_the_test_makes_it_stale() {
    let mut rig = Rig::lit();
    rig.ask(KmsOp::Present { crtc: DP2 });
    let prepared = rig.configure();
    assert_eq!(rig.ask(prepared), Admission::Deferred);

    rig.order.hotplugged();
    rig.vblank();
    assert_eq!(rig.stale, [prepared]);
    assert_eq!(
        rig.calls(),
        [QUEUE, TtyEntry::Flip],
        "no TEST of the stale one"
    );
    assert_eq!(rig.ask(rig.configure()), Admission::Run);

    assert_eq!(rig.calls(), [PASSED]);
}

/// A VRR try asked while the session is paused is not made until the activation; it comes
/// back stale then and is tried (Busy: the activation turned the CRTC off, so its next
/// commit is a modeset, m5a-tables V-E12).
#[test]
fn a_vrr_try_asked_during_a_pause_is_made_after_the_activation() {
    let mut rig = Rig::lit();
    rig.kms.pause();
    rig.order.paused();
    let asked = rig.try_vrr(true);

    assert_eq!(rig.ask(asked), Admission::Deferred);
    rig.run_ready();
    assert!(rig.stale.is_empty(), "nothing comes back while paused");
    rig.kms
        .activate(&[(dp2::CONNECTOR, ConnectorColorState::SDR)])
        .unwrap();
    rig.order.activated();
    rig.run_ready();
    assert_eq!(rig.stale, [asked]);
    assert_eq!(rig.ask(rig.try_vrr(true)), Admission::Run);

    assert_eq!(
        rig.calls(),
        [
            TtyEntry::KmsPause,
            TtyEntry::KmsActivate,
            TtyEntry::TryVrr {
                on: true,
                outcome: Some(crate::output::vrr::VrrTry::Busy)
            },
        ]
    );
}

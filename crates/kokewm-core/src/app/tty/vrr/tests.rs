// SPDX-License-Identifier: GPL-3.0-or-later
//! The VRR of a TTY head (m5a-plan V2; m5a-tables 4.1 and 4.4). L0: the capability of a
//! head. L2: DP-2's head on the testkit's fakes (its scanout chain and the KMS device,
//! sharing one journal and device state) behind its presenter and the device's order,
//! driven the way the app drives it (`TtyApp`'s `step_vrr`, `run_kms_order`,
//! `vrr_after_color_switch` and the flips, pauses and DPMS of `tty`), checked in the
//! journal and in the values the device's CRTC took.

use koke_resource::census::Census;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind, RenderElement};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::{Rectangle, Transform};
use std::ops::{Deref, DerefMut};

use super::{HeadVrr, VrrCapability, VrrNeed, VrrToggle};
use crate::app::tty::kms_order::{Admission, KmsOp, KmsOrder, Ready};
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::color::{ConnectorColor as _, ConnectorColorState};
use crate::backend::tty::edid::vrr::{VrrRange, VrrRangeError, VrrRangeSource, vrr_range};
use crate::backend::tty::kms::KmsSession as _;
use crate::output::drm::{
    DrawnFrame, DrmPresenter, Queued, ScanoutChain, ScanoutDepth, ScanoutError,
};
use crate::output::vrr::{ModesetVrr, VrrTry};
use crate::output::{OutputPresenter as _, PlaneFlags, PresentOutcome, PresentRenderer};
use crate::testkit::fake_color_kms::dp2;
use crate::testkit::fake_scanout::{CommitFailure, FakeScanout};
use crate::testkit::fake_tty::{FakeKms, dp2_connector, dp4_connector, hdmi_a2_connector};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

const CRTC: u32 = dp2::CRTC;

/// The masked EDID of this machine's monitor on `connector` (a fixture).
fn edid(connector: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/edid/{connector}.bin",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// DP-2 as this desk has it: vrr_capable, 48-160 Hz from its EDID.
fn dp2_facts() -> HeadFacts {
    HeadFacts::read(dp2_connector(), Some(&edid("DP-2"))).with_vrr_capable(Some(true))
}

fn dp2_range() -> VrrRange {
    VrrRange {
        min_hz: 48,
        max_hz: 160,
        source: VrrRangeSource::Edid14Range,
    }
}

/// m5a-tables 4.1 (L0): only a vrr_capable connector whose EDID states a range the mode's
/// refresh lies in can run at a variable refresh.
#[test]
fn the_capability_of_a_head() {
    let range = Ok(Some(dp2_range()));
    let table = [
        (
            Some(true),
            range,
            143_998,
            VrrCapability::Capable {
                range: dp2_range(),
                max_mhz: 143_998,
            },
        ),
        (
            Some(true),
            range,
            60_000,
            VrrCapability::Capable {
                range: dp2_range(),
                max_mhz: 60_000,
            },
        ),
        (Some(false), range, 60_000, VrrCapability::NotCapable),
        (None, range, 60_000, VrrCapability::NotCapable),
        (Some(true), Ok(None), 60_000, VrrCapability::NoRange(None)),
        (
            Some(true),
            Err(VrrRangeError::NoBaseBlock),
            60_000,
            VrrCapability::NoRange(Some(VrrRangeError::NoBaseBlock)),
        ),
        (
            Some(true),
            range,
            30_000,
            VrrCapability::NoRange(Some(VrrRangeError::OutsideMode {
                range: dp2_range(),
                refresh_mhz: 30_000,
            })),
        ),
    ];

    for (vrr_capable, range, refresh_mhz, capability) in table {
        assert_eq!(
            VrrCapability::of(vrr_capable, &range, refresh_mhz),
            capability,
            "{vrr_capable:?}, {range:?}, {refresh_mhz}"
        );
    }
}

/// This desk's heads: only DP-2 can (its fixture EDID's range, vrr_capable set); DP-4 is
/// vrr_capable 0, HDMI-A-2 has no vrr_capable.
#[test]
fn this_desks_heads_read_their_capability_from_their_facts() {
    assert_eq!(vrr_range(&edid("DP-2")), Ok(Some(dp2_range())));
    let dp4 = HeadFacts::read(dp4_connector(), Some(&edid("DP-4"))).with_vrr_capable(Some(false));
    let hdmi = HeadFacts::read(hdmi_a2_connector(), Some(&edid("HDMI-A-2")));
    let mut vrr = HeadVrr::new();

    assert!(!vrr.adopted(&dp4, 60_000));
    assert_eq!(vrr.capability(), VrrCapability::NotCapable);
    assert!(!vrr.adopted(&hdmi, 60_000));
    assert_eq!(vrr.capability(), VrrCapability::NotCapable);
    vrr.adopted(&dp2_facts(), 143_998);
    assert!(vrr.capability().is_capable());
}

/// The fake chain, whose VRR tries fail as KMS may fail a TEST_ONLY commit for another
/// reason than a refusal (ENOMEM: cp-m5a-2-review B3-1) while [`FlakyTries::fail_tries`]
/// says so; the journal tells such a try without an outcome. Everything else is the fake's.
struct FlakyTries {
    chain: FakeScanout<MemfdAllocator>,
    journal: TtyJournal,
    failing: u32,
}

impl FlakyTries {
    /// The next `tries` VRR tries fail.
    fn fail_tries(&mut self, tries: u32) {
        self.failing = tries;
    }
}

impl Deref for FlakyTries {
    type Target = FakeScanout<MemfdAllocator>;

    fn deref(&self) -> &Self::Target {
        &self.chain
    }
}

impl DerefMut for FlakyTries {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.chain
    }
}

impl ScanoutChain for FlakyTries {
    fn draw<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        flags: PlaneFlags,
    ) -> Result<DrawnFrame, ScanoutError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        self.chain.draw(r, elements, flags)
    }

    fn queue(&mut self) -> Result<Queued, ScanoutError> {
        self.chain.queue()
    }

    fn flipped(&mut self) -> Result<bool, ScanoutError> {
        self.chain.flipped()
    }

    fn forget_contents(&mut self) {
        self.chain.forget_contents();
    }

    fn resume(&mut self) -> Result<(), ScanoutError> {
        self.chain.resume()
    }

    fn turn_off(&mut self) -> Result<(), ScanoutError> {
        self.chain.turn_off()
    }

    fn abandon_flip(&mut self) -> Result<(), ScanoutError> {
        self.chain.abandon_flip()
    }

    fn set_format(&mut self, depth: ScanoutDepth) -> Result<(), ScanoutError> {
        self.chain.set_format(depth)
    }

    fn depth(&self) -> ScanoutDepth {
        self.chain.depth()
    }

    fn swapchain_format(&self) -> Option<Format> {
        self.chain.swapchain_format()
    }

    fn cursor_plane(&self) -> Option<koke_geom::Size<i32, koke_geom::OutputPhysical>> {
        self.chain.cursor_plane()
    }

    fn follow(&mut self, output: &Output) {
        self.chain.follow(output);
    }

    fn follows(&self, output: &Output) -> bool {
        self.chain.follows(output)
    }

    fn try_vrr(&mut self, on: bool) -> Result<VrrTry, ScanoutError> {
        if self.failing == 0 {
            return self.chain.try_vrr(on);
        }
        self.failing -= 1;
        self.journal.record(TtyEntry::TryVrr { on, outcome: None });
        Err(ScanoutError::Kms(Box::new(
            std::io::Error::from_raw_os_error(rustix::io::Errno::NOMEM.raw_os_error()),
        )))
    }

    fn next_vrr(&self) -> bool {
        self.chain.next_vrr()
    }

    fn vrr_change_pending(&self) -> bool {
        self.chain.vrr_change_pending()
    }

    fn vrr_in_modeset(&mut self, on: bool) -> Result<ModesetVrr, ScanoutError> {
        self.chain.vrr_in_modeset(on)
    }
}

/// DP-2's head, its presenter on the fake chain and the device's order, driven as the app
/// drives them; its part changes on each frame [`Rig::frame`] draws.
struct Rig {
    order: KmsOrder,
    presenter: DrmPresenter<FlakyTries>,
    kms: FakeKms,
    journal: TtyJournal,
    device: DeviceState,
    renderer: RecordingRenderer,
    _output: Output,
    part: Id,
    commit: CommitCounter,
    vrr: HeadVrr,
    /// The frames the head's VRR asked for so far.
    frames_asked: usize,
}

impl Rig {
    /// The head of `facts` lit in a mode of `refresh_mhz` (its first frame, a modeset,
    /// queued and flipped); the journal is then empty.
    fn lit(facts: &HeadFacts, refresh_mhz: u32) -> Self {
        let output = Output::new(
            "vrr-test".into(),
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
            device.clone(),
        );
        let mut vrr = HeadVrr::new();
        let mut presenter = DrmPresenter::new(FlakyTries {
            chain,
            journal: journal.clone(),
            failing: 0,
        });
        presenter.want_vrr(vrr.adopted(facts, refresh_mhz));
        let mut rig = Self {
            order: KmsOrder::new(),
            presenter,
            kms,
            journal,
            device,
            renderer: RecordingRenderer::new(),
            _output: output,
            part: Id::new(),
            commit: CommitCounter::default(),
            vrr,
            frames_asked: 0,
        };
        rig.frame();
        rig.journal.take();
        rig
    }

    /// DP-2 lit at 143.998 Hz.
    fn dp2() -> Self {
        Self::lit(&dp2_facts(), 143_998)
    }

    /// Asks VRR `on` of the head (`TtyApp::set_head_vrr`).
    fn want(&mut self, on: bool) {
        if self.vrr.want(on, &mut self.presenter) {
            self.step();
        }
    }

    /// `TtyApp::step_vrr`.
    fn step(&mut self) {
        let need = self.vrr.step(CRTC, &mut self.presenter, &mut self.order);
        self.need(need);
    }

    fn need(&mut self, need: VrrNeed) {
        if need == VrrNeed::Frame {
            self.frames_asked += 1;
        }
    }

    /// `TtyApp::run_kms_order`.
    fn run_ready(&mut self) {
        while let Some(ready) = self.order.next_ready() {
            match ready {
                Ready::Run(KmsOp::TryVrr { generation, .. }) => {
                    let need = self.vrr.run(&mut self.presenter, generation);
                    self.need(need);
                }
                Ready::Stale(KmsOp::TryVrr { .. }) => self.step(),
                Ready::Run(KmsOp::SwitchColor { .. }) => self.switch_color(hdr()),
                other => panic!("not asked: {other:?}"),
            }
        }
    }

    /// Presents with the part changed, or as it is: a queued frame's flip is pending.
    fn present(&mut self, changed: bool) -> Result<PresentOutcome, crate::output::PresentError> {
        if changed {
            self.commit.increment();
        }
        let part = SolidColorRenderElement::new(
            self.part.clone(),
            Rectangle::new((8, 8).into(), (16, 16).into()),
            self.commit,
            Color32F::new(1.0, 0.0, 0.0, 1.0),
            Kind::Unspecified,
        );
        assert_eq!(
            self.order.request(KmsOp::Present { crtc: CRTC }),
            Admission::Run
        );
        let outcome = self
            .presenter
            .present(&mut self.renderer, &[part], PlaneFlags::COMPOSITE);
        if let Ok(PresentOutcome::Queued(..)) = outcome {
            self.order.flip_queued(CRTC);
        }
        outcome
    }

    /// The pending flip happens (`TtyApp::on_vblank`).
    fn vblank(&mut self) {
        self.presenter
            .flipped()
            .expect("a flip")
            .expect("a flip was pending");
        self.order.flip_done(CRTC);
        self.run_ready();
        self.step();
    }

    /// A changed frame, queued and flipped.
    fn frame(&mut self) {
        self.present(true).expect("a frame");
        self.vblank();
    }

    /// Presents the part unchanged; flips a frame queued (one the VRR asked for).
    fn idle_frame(&mut self) -> bool {
        let queued = matches!(self.present(false), Ok(PresentOutcome::Queued(..)));
        if queued {
            self.vblank();
        }
        queued
    }

    /// Presents unchanged until nothing is left to show.
    fn settle(&mut self) {
        for _ in 0..8 {
            if !self.idle_frame() {
                return;
            }
        }
        panic!("the head did not settle");
    }

    /// The color switch of the head to `state` (its blocking commit while no flip is
    /// pending, `TtyApp::vrr_after_color_switch`).
    fn switch_color(&mut self, state: ConnectorColorState) {
        let read_back = self.kms.apply(&state).expect("the color written");
        self.order.color_changed();
        let need = self
            .vrr
            .color_switched(read_back.vrr_enabled, &mut self.presenter);
        self.need(need);
        self.run_ready();
        self.step();
    }

    /// The session pauses (`TtyApp::pause`).
    fn pause(&mut self) {
        self.kms.pause();
        self.order.paused();
    }

    /// The session is activated again (`TtyApp::resumed`): the activation turned the CRTC
    /// off, and the head's presenter reads it back.
    fn activate(&mut self) {
        self.kms
            .activate(&[(dp2::CONNECTOR, ConnectorColorState::SDR)])
            .expect("activated");
        self.presenter.resume().expect("resumed");
        self.order.activated();
        self.run_ready();
        self.step();
    }

    /// The journal's VRR tries and modesets since it was last taken.
    fn vrr_calls(&self) -> Vec<TtyEntry> {
        self.journal
            .take()
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    TtyEntry::TryVrr { .. }
                        | TtyEntry::ModesetVrr { .. }
                        | TtyEntry::Queue { modeset: true }
                )
            })
            .collect()
    }

    fn vrr_changes(&self) -> Vec<bool> {
        self.device.vrr_changes(CRTC)
    }

    fn applied(&self) -> Option<bool> {
        self.presenter.vrr().applied
    }
}

fn hdr() -> ConnectorColorState {
    use crate::backend::tty::color::{Colorspace, HdrStaticMetadata};
    ConnectorColorState {
        colorspace: Colorspace::Bt2020Rgb,
        hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(1107.1, 972.2, 0.1064)),
        max_bpc: 10,
    }
}

fn tried(on: bool, outcome: VrrTry) -> TtyEntry {
    TtyEntry::TryVrr {
        on,
        outcome: Some(outcome),
    }
}

/// A try that failed ([`FlakyTries`]).
fn failed(on: bool) -> TtyEntry {
    TtyEntry::TryVrr { on, outcome: None }
}

/// m5a-plan V2's L2: only a vrr_capable DP head whose EDID states a range for its mode
/// asks; HDMI, vrr_capable 0, no range and a mode below the range never try.
#[test]
fn only_a_vrr_capable_dp_head_asks_for_vrr() {
    let heads = [
        (dp2_facts(), 143_998, true),
        (dp2_facts(), 30_000, false),
        (
            HeadFacts::read(dp2_connector(), None).with_vrr_capable(Some(true)),
            143_998,
            false,
        ),
        (
            HeadFacts::read(dp4_connector(), Some(&edid("DP-4"))).with_vrr_capable(Some(false)),
            60_000,
            false,
        ),
        (
            HeadFacts::read(hdmi_a2_connector(), Some(&edid("HDMI-A-2"))),
            60_000,
            false,
        ),
    ];

    for (facts, refresh_mhz, asks) in heads {
        let mut rig = Rig::lit(&facts, refresh_mhz);
        rig.want(true);
        rig.settle();

        let calls = rig.vrr_calls();
        let name = &facts.connector.name;
        if asks {
            assert_eq!(calls, [tried(true, VrrTry::Prepared)], "{name}");
            assert_eq!(rig.vrr_changes(), [false, true], "{name}");
            assert_eq!(rig.applied(), Some(true), "{name}");
        } else {
            assert!(calls.is_empty(), "{name} at {refresh_mhz}: {calls:?}");
            assert_eq!(rig.vrr_changes(), [false], "{name}");
        }
    }
}

/// m5a-tables V-E5 and V-E9: a value prepared is applied only once the flip of the frame
/// that carried it happened; the head asks for that frame (its screen is still).
#[test]
fn vrr_is_applied_only_after_the_flip() {
    let mut rig = Rig::dp2();
    rig.settle();

    rig.want(true);
    assert_eq!(rig.frames_asked, 1, "a frame to carry it");
    assert_eq!(rig.applied(), Some(false));
    assert!(matches!(rig.present(false), Ok(PresentOutcome::Queued(..))));
    assert_eq!(rig.applied(), Some(false), "queued, not applied");
    assert_eq!(rig.presenter.vrr().queued.map(|(on, _)| on), Some(true));
    rig.vblank();

    assert_eq!(rig.applied(), Some(true));
    assert_eq!(rig.vrr_calls(), [tried(true, VrrTry::Prepared)]);
}

/// m5a-tables V-E6 and 12 の 4: a value KMS refuses without a modeset changes nothing (no
/// modeset is made or reserved, the CRTC keeps its value), no try is made again, and the
/// modesets made anyway (DPMS off and on here) carry the value wanted.
#[test]
fn a_value_refused_without_a_modeset_changes_nothing_and_rides_on_the_next_modeset() {
    let mut rig = Rig::dp2();
    rig.presenter.chain_mut().set_vrr_needs_modeset(true);

    rig.want(true);
    rig.settle();
    for _ in 0..3 {
        rig.frame();
    }
    rig.want(false);
    rig.want(true);

    assert_eq!(rig.vrr_calls(), [tried(true, VrrTry::Refused)]);
    assert_eq!(rig.vrr.toggle(), VrrToggle::NeedsModeset);
    assert_eq!(rig.vrr_changes(), [false]);
    assert!(!rig.presenter.vrr().prepared);
    assert_eq!(rig.frames_asked, 0);

    rig.presenter.turn_off().expect("DPMS off");
    rig.presenter.resume().expect("DPMS on");
    rig.frame();

    assert_eq!(
        rig.vrr_calls(),
        [
            TtyEntry::ModesetVrr {
                on: true,
                outcome: Some(crate::output::vrr::ModesetVrr::Set)
            },
            TtyEntry::Queue { modeset: true },
        ],
        "only the modeset of DPMS on"
    );
    assert_eq!(rig.vrr_changes(), [false, true]);
    assert_eq!(rig.applied(), Some(true));
}

/// m5a-tables V-E8: a commit KMS refuses puts the prepared value back; it is tried again
/// once the next flip is done, and applied with the frame after it.
#[test]
fn a_refused_commit_puts_the_value_back_and_it_is_tried_again() {
    let mut rig = Rig::dp2();
    rig.settle();
    rig.want(true);
    rig.presenter
        .chain_mut()
        .fail_next_queue(CommitFailure::Kms);

    assert!(rig.present(false).is_err(), "refused");
    assert!(!rig.presenter.vrr().prepared, "put back");
    rig.frame();
    rig.settle();

    assert_eq!(
        rig.vrr_calls(),
        [tried(true, VrrTry::Prepared), tried(true, VrrTry::Prepared)]
    );
    assert_eq!(rig.vrr_changes(), [false, true]);
    assert_eq!(rig.applied(), Some(true));
}

/// m5a-tables V-E2 and 4.11: a try asked while the head's flip is pending waits for the
/// flip, and is made before the next frame is drawn.
#[test]
fn a_try_asked_while_a_flip_is_pending_is_made_after_it() {
    let mut rig = Rig::dp2();
    rig.present(true).expect("queued");

    rig.want(true);
    assert!(
        rig.vrr_calls().is_empty(),
        "nothing touches the CRTC before its flip"
    );
    rig.vblank();
    assert_eq!(rig.vrr_calls(), [tried(true, VrrTry::Prepared)]);
    rig.settle();

    assert_eq!(rig.vrr_changes(), [false, true]);
}

/// m5a-tables 5.3 (3) hotplug × VRR: a hotplug while a try waits for the flip moves the
/// device's generation on; at the flip the try comes back stale and is asked again in the new
/// generation, and made once: VRR is applied as without the hotplug.
#[test]
fn a_try_waiting_through_a_hotplug_is_stale_and_asked_again() {
    let mut rig = Rig::dp2();
    rig.present(true).expect("queued");
    rig.want(true);
    let asked = rig.order.generation();

    rig.order.hotplugged();
    assert_ne!(rig.order.generation(), asked, "the generation goes on");
    rig.vblank();
    assert_eq!(
        rig.vrr_calls(),
        [tried(true, VrrTry::Prepared)],
        "made once"
    );
    rig.settle();

    assert_eq!(rig.vrr_changes(), [false, true]);
}

/// m5a-tables V-E13 and 4.11: a color switch and a try asked together while the flip is
/// pending run after it, the color first; the try, prepared before the color changed, is
/// asked again and made. A color switch while VRR is on leaves it on.
#[test]
fn a_color_switch_and_a_try_run_in_order_and_the_wish_holds_after_the_switch() {
    let mut rig = Rig::dp2();
    rig.present(true).expect("queued");

    assert_eq!(
        rig.order.request(KmsOp::SwitchColor { crtc: CRTC }),
        Admission::Deferred
    );
    rig.want(true);
    rig.vblank();
    rig.settle();
    assert_eq!(rig.applied(), Some(true));
    rig.switch_color(ConnectorColorState::SDR);
    rig.settle();

    let calls: Vec<_> = rig
        .journal
        .entries()
        .into_iter()
        .filter(|e| matches!(e, TtyEntry::ColorApply(_) | TtyEntry::TryVrr { .. }))
        .collect();
    assert_eq!(
        calls,
        [
            TtyEntry::ColorApply(hdr()),
            tried(true, VrrTry::Prepared),
            TtyEntry::ColorApply(ConnectorColorState::SDR),
        ]
    );
    assert_eq!(rig.vrr_changes(), [false, true]);
    assert_eq!(rig.applied(), Some(true));
}

/// m5a-tables V-E13: a color commit that reads VRR_ENABLED back other than applied (the
/// kernel lost it) makes the head ask for a frame, whose flip writes the value again.
#[test]
fn a_color_commit_reading_back_another_value_gets_a_frame_that_writes_it_again() {
    let mut rig = Rig::dp2();
    rig.want(true);
    rig.settle();
    let asked = rig.frames_asked;
    rig.device.write_vrr(CRTC, false);

    rig.switch_color(ConnectorColorState::SDR);
    assert_eq!(rig.frames_asked, asked + 1);
    assert!(rig.idle_frame(), "a frame");

    assert_eq!(rig.vrr_changes(), [false, true, false, true]);
    assert_eq!(rig.applied(), Some(true));
}

/// m5a-tables V-E12 and 4.11: across a VT round trip the value wanted holds (the
/// activation's modeset writes it again, no change of the CRTC's), and a wish changed while
/// paused is not tried then: asked again after the activation, it is busy, and the
/// activation's modeset carries it, with no modeset of its own.
#[test]
fn a_vt_round_trip_keeps_the_vrr_wanted() {
    let mut rig = Rig::dp2();
    rig.want(true);
    rig.settle();
    rig.journal.take();

    rig.pause();
    rig.activate();
    rig.frame();
    rig.settle();
    assert_eq!(rig.vrr_calls(), [TtyEntry::Queue { modeset: true }]);
    assert_eq!(rig.vrr_changes(), [false, true]);
    assert_eq!(rig.applied(), Some(true));

    rig.pause();
    rig.want(false);
    assert!(rig.vrr_calls().is_empty(), "nothing is tried while paused");
    rig.activate();
    rig.frame();
    rig.settle();

    assert_eq!(
        rig.vrr_calls(),
        [
            tried(false, VrrTry::Busy),
            TtyEntry::ModesetVrr {
                on: false,
                outcome: Some(crate::output::vrr::ModesetVrr::Set)
            },
            TtyEntry::Queue { modeset: true },
        ],
        "the activation's modeset carries it"
    );
    assert_eq!(rig.vrr_changes(), [false, true, false]);
    assert_eq!(rig.applied(), Some(false));
}

/// m5a-tables V-E11: DPMS off keeps the value applied; a wish changed while the head is off
/// is carried by the modeset that lights it again.
#[test]
fn a_wish_changed_while_dpms_is_off_rides_on_the_modeset_lighting_it() {
    let mut rig = Rig::dp2();
    rig.want(true);
    rig.settle();
    rig.journal.take();

    rig.presenter.turn_off().expect("DPMS off");
    assert_eq!(rig.applied(), Some(true));
    // The app makes no try for a head that is off; the wish holds for its modesets.
    assert!(rig.vrr.want(false, &mut rig.presenter));
    rig.presenter.resume().expect("DPMS on");
    rig.frame();
    rig.settle();

    assert_eq!(
        rig.vrr_calls(),
        [
            TtyEntry::ModesetVrr {
                on: false,
                outcome: Some(crate::output::vrr::ModesetVrr::Set)
            },
            TtyEntry::Queue { modeset: true },
        ]
    );
    assert_eq!(rig.vrr_changes(), [false, true, false]);
    assert_eq!(rig.applied(), Some(false));
}

/// m5a-tables V-E15: a device rebuild (the render state invalidated, a composite owed)
/// changes no value and makes no try.
#[test]
fn a_rebuild_changes_no_vrr_value() {
    let mut rig = Rig::dp2();
    rig.want(true);
    rig.settle();
    rig.journal.take();

    rig.presenter.reset_buffer_ages();
    rig.presenter.composite_next();
    rig.frame();
    rig.settle();

    assert!(rig.vrr_calls().is_empty());
    assert_eq!(rig.vrr_changes(), [false, true]);
}

/// cp-m5a-p-review P3-1: KMS refusing the value together with what the frames carrying it
/// change (the screen changes on every frame) puts it back each time; after two refusals in
/// a row the head rests its tries, until the wish changes. On a still screen the frame of its
/// own carries it.
#[test]
fn refused_carries_in_a_row_rest_the_tries_and_a_still_frame_carries_the_value() {
    let mut rig = Rig::dp2();
    rig.presenter.chain_mut().refuse_vrr_with_changes(true);

    rig.want(true);
    for _ in 0..4 {
        match rig.present(true) {
            Ok(_) => rig.vblank(),
            Err(e) => assert!(matches!(&e, crate::output::PresentError::Kms(_)), "{e:?}"),
        }
    }
    assert_eq!(rig.presenter.vrr_carry_refusals(), 2);
    assert_eq!(
        rig.vrr_calls(),
        [tried(true, VrrTry::Prepared), tried(true, VrrTry::Prepared)],
        "no third try"
    );
    assert_eq!(rig.vrr_changes(), [false]);

    rig.settle();
    rig.want(false);
    rig.want(true);
    rig.settle();

    assert_eq!(rig.vrr_calls(), [tried(true, VrrTry::Prepared)]);
    assert_eq!(rig.vrr_changes(), [false, true]);
    assert_eq!(rig.applied(), Some(true));
}

/// The toggle KMS answered for a monitor is forgotten when another monitor is adopted on the
/// head; the wish holds across adoptions.
#[test]
fn another_monitor_forgets_the_toggle_and_keeps_the_wish() {
    let mut rig = Rig::dp2();
    rig.presenter.chain_mut().set_vrr_needs_modeset(true);
    rig.want(true);
    assert_eq!(rig.vrr.toggle(), VrrToggle::NeedsModeset);

    assert!(rig.vrr.adopted(&dp2_facts(), 143_998), "the wish holds");
    assert_eq!(
        rig.vrr.toggle(),
        VrrToggle::NeedsModeset,
        "the same monitor"
    );
    let mut other = dp2_facts();
    other.identity.serial = "another".into();
    assert!(rig.vrr.adopted(&other, 143_998));

    assert_eq!(rig.vrr.toggle(), VrrToggle::Unknown);
}

/// ADR-041: a mirror runs at a fixed refresh whatever is asked of it, and what is asked is on
/// the modeset that ends the mirroring, which is the only one a monitor that needs one gets.
#[test]
fn a_mirror_runs_at_a_fixed_refresh_and_keeps_the_wish() {
    let mut rig = Rig::dp2();
    rig.presenter.chain_mut().set_vrr_needs_modeset(true);
    rig.want(true);

    rig.vrr.mirrors_at_adoption(true);
    assert!(!rig.vrr.adopted(&dp2_facts(), 143_998));
    rig.want(false);
    rig.want(true);
    assert!(!rig.vrr.wanted());

    rig.vrr.mirrors_at_adoption(false);
    assert!(rig.vrr.adopted(&dp2_facts(), 143_998), "the wish holds");
}

/// cp-m5a-2-review B3-1: a try that fails for another reason than a refusal (a TEST_ONLY
/// commit's ENOMEM) on a still screen gets a composited frame of its own, after whose flip
/// it is tried again; the value then rides on a frame of its own and is applied at its flip.
#[test]
fn a_try_that_fails_once_is_made_again_after_the_flip_of_a_frame_it_asks_for() {
    let mut rig = Rig::dp2();
    rig.settle();
    rig.presenter.chain_mut().fail_tries(1);

    rig.want(true);
    assert_eq!(rig.vrr_calls(), [failed(true)]);
    assert_eq!(
        rig.frames_asked, 1,
        "a frame, after whose flip the try is made again"
    );
    assert!(rig.idle_frame(), "the still screen is composited again");
    assert_eq!(rig.vrr_calls(), [tried(true, VrrTry::Prepared)]);
    assert_eq!(
        rig.applied(),
        Some(false),
        "that frame carried the value before"
    );
    assert_eq!(rig.frames_asked, 2);
    rig.settle();

    assert_eq!(rig.vrr_changes(), [false, true]);
    assert_eq!(rig.applied(), Some(true));
}

/// B3-1: tries that keep failing rest after two in a row (the first asked for a frame, the
/// second none), whatever flips come, until the wish changes or the device's configuration
/// generation goes on (a color switch here; the session's activation, a hotplug and a
/// configuration alike).
#[test]
fn tries_that_keep_failing_rest_until_the_wish_or_the_generation_changes() {
    let mut rig = Rig::dp2();
    rig.settle();
    rig.presenter.chain_mut().fail_tries(u32::MAX);

    rig.want(true);
    rig.settle();
    for _ in 0..3 {
        rig.frame();
    }
    assert_eq!(
        rig.vrr_calls(),
        [failed(true), failed(true)],
        "no third try"
    );
    assert_eq!(rig.frames_asked, 1);

    rig.want(false);
    rig.want(true);
    rig.settle();
    assert_eq!(
        rig.vrr_calls(),
        [failed(true), failed(true)],
        "a new wish tries again, and rests again"
    );
    assert_eq!(rig.frames_asked, 2);

    rig.presenter.chain_mut().fail_tries(0);
    rig.switch_color(hdr());
    rig.settle();
    assert_eq!(rig.vrr_calls(), [tried(true, VrrTry::Prepared)]);
    assert_eq!(rig.vrr_changes(), [false, true]);
    assert_eq!(rig.applied(), Some(true));
}

/// The S9 log's VRR lines (m5a-s9 3.3; cp-m5a-3-review E4-3): a head's steps (`vrr
/// prepared`, `vrr queued`, `vrr applied`, `vrr refused`) and its policy's (`vrr requested`,
/// `vrr exit`, `vrr cooldown`), as kokewm's log format writes them, are the lines of the
/// shared fixture `tests/fixtures/s9-log.txt` logged here (the time only by its shape),
/// which the e2e's `tty_report::names` reads as S9's report reads kokewm.log.
#[test]
fn the_vrr_steps_write_the_pinned_lines() {
    use crate::app::vrr::{VrrPolicyStep, VrrReason};
    use crate::testkit::log_capture::written;

    const PINNED: &str = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/s9-log.txt"
    ));
    let ((), text) = written(|| {
        let mut rig = Rig::dp2();
        rig.settle();
        rig.want(true);
        assert!(matches!(rig.present(false), Ok(PresentOutcome::Queued(..))));
        rig.step();
        rig.vblank();
        let mut refusing = Rig::dp2();
        refusing.presenter.chain_mut().set_vrr_needs_modeset(true);
        refusing.want(true);
        let name = "DP-2";
        super::policy::log_step(name, VrrPolicyStep::Entered(VrrReason::Fullscreen));
        super::policy::log_step(name, VrrPolicyStep::Exited(VrrReason::Locked));
        super::policy::log_step(
            name,
            VrrPolicyStep::Waits {
                reason: VrrReason::Game,
                until: koke_time::MonoTime::from_since_origin(std::time::Duration::from_secs(9)),
            },
        );
    });

    // A line's time (up to the first space) by its shape: its digits as 0.
    let shape = |line: &str| {
        let (time, rest) = line.split_once(' ').unwrap_or((line, ""));
        (
            time.replace(|c: char| c.is_ascii_digit(), "0"),
            rest.to_owned(),
        )
    };
    let here = |line: &&str| line.contains(" kokewm_core::app::tty::vrr");
    assert_eq!(
        text.lines().filter(here).map(shape).collect::<Vec<_>>(),
        PINNED.lines().filter(here).map(shape).collect::<Vec<_>>(),
        "written:\n{text}"
    );
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! L2 (m5a-plan X1, 4.8, m5a-tables 5.3 (2)): configurations prepared, TESTed and applied on
//! the fake KMS device of this desk (DP-2, HDMI-A-2, DP-4), through the device's
//! [`KmsOrder`]; and the first frame of a chain made of a prepared buffer, on the scanout
//! fake that runs Smithay's swapchain.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use koke_geom::Size;
use koke_resource::census::Census;
use rustix::io::Errno;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Allocator, Buffer as _, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::{Mode as OutputMode, Output, PhysicalProperties, Subpixel};
use smithay::utils::Rectangle;
use tracing::Level;

use super::*;
use crate::app::control::ControlError;
use crate::app::output_change::{HeadsChangeFailure, HeadsChangeOutcome};
use crate::app::output_config::ConfigureOutputsError;
use crate::app::tty::kms_order::KmsOp;
use crate::app::tty::outputs::HeadFacts;
use crate::backend::tty::color::{Colorspace, HdrStaticMetadata};
use crate::backend::tty::device_test::Unavailable;
use crate::backend::tty::kms::KmsSession as _;
use crate::drm_modifiers::{I915_4_TILED, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC};
use crate::output::PlaneFlags;
use crate::output::configure::Mode;
use crate::output::drm::{PreparedFirst, ScanoutChain};
use crate::testkit::fake_scanout::{DrawFailure, FakeScanout};
use crate::testkit::fake_tty::{
    CRTCS, ConfigRefusal, FakeCrtc, FakeKms, a770_scanout_formats, dp2_connector, dp4_connector,
    hdmi_a2_connector,
};
use crate::testkit::log_capture::capture;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::RecordingRenderer;
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

fn dp2() -> HeadId {
    HeadId(dp2_connector().id)
}

fn hdmi() -> HeadId {
    HeadId(hdmi_a2_connector().id)
}

fn dp4() -> HeadId {
    HeadId(dp4_connector().id)
}

fn mode(w: i32, h: i32, refresh_mhz: u32) -> Mode {
    Mode {
        size: Size::new(w, h).expect("a valid size"),
        refresh_mhz,
    }
}

fn uhd() -> Mode {
    mode(3840, 2160, 60_000)
}

fn uhd_144() -> Mode {
    mode(3840, 2160, 143_998)
}

fn fhd() -> Mode {
    mode(1920, 1080, 60_000)
}

fn enable(head: HeadId, mode: Mode) -> KmsStep {
    KmsStep::Enable { head, mode }
}

fn candidate(kms: &[KmsStep]) -> CandidateConfig {
    CandidateConfig {
        kms: kms.to_vec(),
        starts: BTreeMap::new(),
    }
}

/// What the holder was asked, in order.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Held {
    Released(HeadId),
    Adopted(HeadId, Drive),
    RollingBack,
}

/// The app's outputs: the chains by head (each first frame lights its CRTC on the device),
/// what it was asked, the heads whose first frame KMS refuses, those whose first frame
/// fails for want of fds (the adoption's refusal), and those whose scene cannot be made
/// (`unrendered`: neither KMS nor the fds).
#[derive(Debug)]
struct Holder {
    device: DeviceState,
    chains: BTreeMap<HeadId, (Drive, FakeCrtc)>,
    calls: Vec<Held>,
    refused_frames: BTreeSet<HeadId>,
    out_of_fds: BTreeSet<HeadId>,
    unrendered: BTreeSet<HeadId>,
    /// A rollback is under way (from `rolling_back` to `rolled_back`).
    rolling: bool,
    /// The heads adopted while a rollback was under way (driven as they were before).
    adopted_rolling_back: Vec<HeadId>,
}

impl ChainHolder<FakeKms> for Holder {
    fn release(&mut self, head: HeadId) {
        self.calls.push(Held::Released(head));
        self.chains.remove(&head);
    }

    fn adopt(
        &mut self,
        _: &mut FakeKms,
        head: HeadId,
        drive: &Drive,
        chain: FakeCrtc,
    ) -> Result<(), ScanoutError> {
        self.calls.push(Held::Adopted(head, *drive));
        if self.rolling {
            self.adopted_rolling_back.push(head);
        }
        if self.refused_frames.contains(&head) {
            return Err(ScanoutError::Kms("the first frame's modeset".into()));
        }
        if self.out_of_fds.contains(&head) {
            return Err(ScanoutError::NotYet(
                "kokeWM is out of fds: the first frame failed: Too many open files (os error 24)"
                    .into(),
            ));
        }
        if self.unrendered.contains(&head) {
            return Err(ScanoutError::Render("its scene: out of memory".into()));
        }
        self.device.light_crtc(chain.crtc());
        self.chains.insert(head, (*drive, chain));
        Ok(())
    }

    fn rolling_back(&mut self) {
        self.calls.push(Held::RollingBack);
        self.rolling = true;
    }

    fn rolled_back(&mut self) {
        self.rolling = false;
    }
}

/// The configuration of this desk's heads on the fake device, through its order.
struct Rig {
    journal: TtyJournal,
    kms: FakeKms,
    heads: TtyHeads,
    holder: Holder,
    order: KmsOrder,
}

impl Rig {
    /// DP-2, HDMI-A-2 and DP-4 connected, none driven.
    fn desk() -> Self {
        let journal = TtyJournal::new();
        let device = DeviceState::new();
        let connectors = vec![dp2_connector(), hdmi_a2_connector(), dp4_connector()];
        let mut kms = FakeKms::new(journal.clone(), device.clone(), &Census::default());
        kms.set_connectors(connectors.clone());
        let facts: Vec<HeadFacts> = connectors
            .into_iter()
            .map(|c| HeadFacts::read(c, None))
            .collect();
        Self {
            journal,
            kms,
            heads: TtyHeads::new(&facts),
            holder: Holder {
                device,
                chains: BTreeMap::new(),
                calls: Vec::new(),
                refused_frames: BTreeSet::new(),
                out_of_fds: BTreeSet::new(),
                unrendered: BTreeSet::new(),
                rolling: false,
                adopted_rolling_back: Vec::new(),
            },
            order: KmsOrder::new(),
        }
    }

    /// The desk with DP-2 at 4K 60 Hz and HDMI-A-2 at 1080p driven (the configurator's way),
    /// the journal and the holder's calls taken.
    fn two_driven() -> Self {
        let mut rig = Self::desk();
        rig.heads
            .configurator(&mut rig.kms, &mut rig.holder)
            .apply(&[enable(dp2(), uhd()), enable(hdmi(), fhd())])
            .expect("two heads driven");
        rig.take();
        rig
    }

    fn configuration(&mut self) -> TtyConfiguration<'_, FakeKms, Holder> {
        self.heads
            .configuration(&mut self.kms, &mut self.holder, &mut self.order)
    }

    /// The journal's entries and the holder's calls so far; both are then empty.
    fn take(&mut self) -> (Vec<TtyEntry>, Vec<Held>) {
        (self.journal.take(), std::mem::take(&mut self.holder.calls))
    }

    /// The modesets and chains made or let go so far (the TESTs left out).
    fn modesets(&self) -> Vec<TtyEntry> {
        self.journal
            .entries()
            .into_iter()
            .filter(|e| !matches!(e, TtyEntry::TestConfiguration { .. }))
            .collect()
    }

    /// The TESTs so far.
    fn tests(&self) -> Vec<Option<Errno>> {
        self.journal
            .entries()
            .into_iter()
            .filter_map(|e| match e {
                TtyEntry::TestConfiguration { refused } => Some(refused),
                _ => None,
            })
            .collect()
    }

    /// How the configurator drives each head, which the holder's chains agree with.
    fn driven(&self) -> BTreeMap<HeadId, Drive> {
        let configured: BTreeMap<HeadId, Drive> = [dp2(), hdmi(), dp4()]
            .into_iter()
            .filter_map(|head| Some((head, *self.heads.driven(head)?)))
            .collect();
        let held: BTreeMap<HeadId, Drive> = self
            .holder
            .chains
            .iter()
            .map(|(&head, (drive, _))| (head, *drive))
            .collect();
        assert_eq!(configured, held, "the holder has the driven heads' chains");
        configured
    }
}

/// m5a-tables 5.3 (2) "TEST: 断り": refused by the device's rules, nothing is turned off and
/// no modeset is made; the heads stay as they were.
#[test]
fn a_configuration_kms_refuses_makes_no_modeset() {
    let mut rig = Rig::two_driven();
    rig.kms
        .refuse_configurations(ConfigRefusal::PixelRate { max_mpixels: 1300 });
    let before = rig.driven();

    let refused = rig.configuration().prepare_tested(&candidate(&[
        enable(dp2(), uhd_144()),
        enable(dp4(), fhd()),
    ]));

    assert!(
        matches!(
            refused,
            Err(NotPrepared::Test(TestError::Refused {
                errno: Errno::INVAL
            }))
        ),
        "{refused:?}"
    );
    assert!(rig.modesets().is_empty(), "{:?}", rig.modesets());
    assert!(rig.holder.calls.is_empty(), "no head let go");
    assert_eq!(rig.driven(), before);
    assert_eq!(
        rig.kms.live_preparations(),
        0,
        "the preparations are let go"
    );
    assert!(
        !rig.tests().is_empty() && rig.tests().iter().all(|t| *t == Some(Errno::INVAL)),
        "{:?}",
        rig.tests()
    );
}

/// The configuration within the rules passes, and its apply turns off, then turns on with
/// the prepared buffers, in the configurator's order.
#[test]
fn a_tested_configuration_is_applied_with_its_prepared_buffers() {
    let mut rig = Rig::two_driven();
    rig.kms
        .refuse_configurations(ConfigRefusal::PixelRate { max_mpixels: 1300 });
    let steps = [KmsStep::Disable(hdmi()), enable(dp4(), fhd())];

    let mut configuration = rig.configuration();
    let prepared = configuration
        .prepare_tested(&candidate(&steps))
        .expect("KMS takes it");
    let formats = prepared.formats();
    configuration.apply(prepared).expect("applied");

    assert_eq!(rig.tests(), [None], "one TEST");
    let (entries, calls) = rig.take();
    let dp4_crtc = rig.heads.driven(dp4()).expect("DP-4 driven").crtc;
    assert_eq!(
        entries,
        [
            TtyEntry::TestConfiguration { refused: None },
            TtyEntry::CrtcOff(CRTCS[1]),
            TtyEntry::CreateChain {
                connector: dp4().0,
                crtc: dp4_crtc,
                implicit: false,
            },
        ]
    );
    assert_eq!(calls[0], Held::Released(hdmi()));
    assert!(matches!(calls[1], Held::Adopted(head, _) if head == dp4()));
    assert_eq!(formats.len(), 1);
    assert_eq!(formats[0].0, dp4());
    assert_eq!(
        rig.kms.first_buffers(),
        BTreeMap::from([(dp4_crtc, formats[0].1)]),
        "DP-4's chain starts with the buffer the TEST tested"
    );
    assert_eq!(
        formats[0].1.code,
        Fourcc::Xrgb8888,
        "an 8-bit SDR head's buffers"
    );
    assert_eq!(rig.kms.live_preparations(), 0, "the chain took the buffer");
    assert_eq!(
        rig.driven().keys().copied().collect::<Vec<_>>(),
        [dp2(), dp4()]
    );
}

/// A head that starts in HDR is prepared and TESTed with its 10-bit buffers, its color and
/// its metadata blob; one with VRR with VRR.
#[test]
fn a_head_is_tested_as_it_starts() {
    let mut rig = Rig::desk();
    let hdr = HeadStart {
        color: ConnectorColorState {
            colorspace: Colorspace::Bt2020Rgb,
            hdr_metadata: Some(HdrStaticMetadata::bt2020_pq(1107.1, 972.2, 0.1064)),
            max_bpc: 10,
        },
        depth: ScanoutDepth::Bits10,
        vrr: true,
    };
    let mut asked = candidate(&[enable(dp2(), uhd())]);
    asked.starts.insert(dp2(), hdr);

    let mut configuration = rig.configuration();
    let prepared = configuration.prepare(&asked).expect("prepared");
    let tested = configuration.test(&prepared);

    tested.expect("KMS takes it");
    assert_eq!(prepared.formats()[0].1.code, Fourcc::Xrgb2101010);
    let end = prepared.end_state();
    assert_eq!(end.heads.len(), 1);
    let head = end.heads[0];
    assert!(head.vrr);
    assert_eq!(head.color.colorspace, Colorspace::Bt2020Rgb);
    assert_eq!(head.color.max_bpc, 10);
    assert!(head.color.metadata_blob.is_some());
}

/// m5a-tables 5.3 (2) "TEST: Inactive、NotMaster": not tested, and that is no refusal; no
/// other buffers are prepared for it.
#[test]
fn a_paused_device_is_unavailable() {
    let mut rig = Rig::two_driven();
    rig.kms.pause();
    rig.order.paused();
    rig.take();

    let unavailable = rig
        .configuration()
        .prepare_tested(&candidate(&[enable(dp4(), fhd())]));

    assert!(
        matches!(
            unavailable,
            Err(NotPrepared::Test(TestError::Unavailable(
                Unavailable::Inactive
            )))
        ),
        "{unavailable:?}"
    );
    assert!(rig.tests().is_empty(), "not tested");
    assert!(rig.modesets().is_empty());
}

/// C4-1 of cp-m5a-1-review: a hotplug between the TEST and the apply makes it stale; nothing
/// is applied.
#[test]
fn a_hotplug_between_the_test_and_the_apply_makes_it_stale() {
    let mut rig = Rig::two_driven();
    assert_eq!(
        rig.order.request(KmsOp::Configure {
            generation: rig.order.generation()
        }),
        Admission::Run
    );
    let prepared = rig
        .configuration()
        .prepare_tested(&candidate(&[
            KmsStep::Disable(hdmi()),
            enable(dp4(), fhd()),
        ]))
        .expect("KMS takes it");
    let before = rig.driven();

    rig.order.hotplugged();
    let stale = rig.configuration().apply(prepared);

    assert!(matches!(stale, Err(ApplyError::Stale)), "{stale:?}");
    assert!(rig.modesets().is_empty(), "{:?}", rig.modesets());
    assert!(rig.holder.calls.is_empty());
    assert_eq!(rig.driven(), before);
    assert_eq!(rig.kms.live_preparations(), 0);
    rig.order.configured(false);
}

/// Prepared, then the generation went on before its TEST: stale, not tested.
#[test]
fn a_configuration_prepared_before_a_change_is_stale_at_its_test() {
    let mut rig = Rig::two_driven();
    let prepared = rig
        .configuration()
        .prepare(&candidate(&[enable(dp4(), fhd())]))
        .expect("prepared");

    rig.order.color_changed();
    let stale = rig.configuration().test(&prepared);

    assert!(matches!(stale, Err(TestError::Stale)), "{stale:?}");
    assert!(rig.tests().is_empty());
}

/// P3.md 7: KMS refuses the clear-color modifier in the device TEST; the configuration is
/// prepared again without it, then with the implicit modifier, each TESTed.
#[test]
fn a_refused_modifier_is_prepared_again_with_the_next_buffers() {
    let mut rig = Rig::desk();
    rig.kms
        .refuse_configurations(ConfigRefusal::Modifier(I915_4_TILED_DG2_RC_CCS_CC));

    let ((prepared, log), tests) = {
        let mut configuration = rig.configuration();
        let (prepared, log) =
            capture(|| configuration.prepare_tested(&candidate(&[enable(dp2(), uhd())])));
        (
            (prepared.expect("the second buffers pass"), log),
            rig.tests(),
        )
    };

    assert_eq!(tests, [Some(Errno::INVAL), None]);
    assert_eq!(prepared.formats()[0].1.modifier, I915_4_TILED_DG2_RC_CCS);
    let again =
        log.lines("KMS refused the configuration; preparing it again with other scanout buffers");
    assert_eq!(again.len(), 1);
    assert_eq!(again[0].level, Level::INFO);

    for modifier in [I915_4_TILED_DG2_RC_CCS, I915_4_TILED, Modifier::Linear] {
        rig.kms
            .refuse_configurations(ConfigRefusal::Modifier(modifier));
    }
    let implicit = rig
        .configuration()
        .prepare_tested(&candidate(&[enable(dp2(), uhd())]))
        .expect("the implicit modifier passes");
    assert_eq!(implicit.formats()[0].1.modifier, Modifier::Invalid);

    rig.kms
        .refuse_configurations(ConfigRefusal::Modifier(Modifier::Invalid));
    let refused = rig
        .configuration()
        .prepare_tested(&candidate(&[enable(dp2(), uhd())]));
    assert!(
        matches!(refused, Err(NotPrepared::Test(TestError::Refused { .. }))),
        "{refused:?}"
    );
}

/// m5a-tables 5.3 (2) "prepare: 形式がない": nothing is touched.
#[test]
fn a_primary_plane_without_the_buffers_refuses_the_preparation() {
    let mut rig = Rig::two_driven();
    rig.kms.set_primary_formats(std::iter::empty().collect());

    let refused = rig.configuration().prepare_tested(&candidate(&[
        KmsStep::Disable(hdmi()),
        enable(dp4(), fhd()),
    ]));

    assert!(
        matches!(
            refused,
            Err(NotPrepared::Prepare(PrepareError::NoPrimaryFormat { .. }))
        ),
        "{refused:?}"
    );
    assert!(rig.journal.entries().is_empty(), "nothing touched");
    assert!(rig.holder.calls.is_empty());
}

/// m5a-tables 5.3 (2) "prepare: FB の export の失敗" (m5a-plan F1's injection): the device
/// cannot make the framebuffer of the second head's prepared buffer; what was prepared for the
/// first is let go, and nothing is touched.
#[test]
fn a_framebuffer_the_device_cannot_make_refuses_the_preparation() {
    let mut rig = Rig::two_driven();
    rig.kms.refuse_framebuffers(dp4_connector().id);

    let refused = rig
        .configuration()
        .prepare_tested(&candidate(&[enable(dp2(), uhd()), enable(dp4(), fhd())]));

    assert!(
        matches!(refused, Err(NotPrepared::Prepare(PrepareError::Kms(_)))),
        "{refused:?}"
    );
    assert_eq!(
        rig.kms.live_preparations(),
        0,
        "the first head's preparation let go"
    );
    assert!(rig.journal.entries().is_empty(), "nothing touched");
    assert!(rig.holder.calls.is_empty());
}

#[test]
fn steps_the_heads_cannot_take_are_refused_before_any_preparation() {
    let mut rig = Rig::two_driven();

    let unknown = rig
        .configuration()
        .prepare(&candidate(&[enable(HeadId(1), fhd())]));
    let no_mode = rig
        .configuration()
        .prepare(&candidate(&[enable(dp4(), mode(640, 480, 60_000))]));

    assert!(
        matches!(
            unknown,
            Err(PrepareError::Configure(ConfigureError::UnknownHead(_)))
        ),
        "{unknown:?}"
    );
    assert!(
        matches!(
            no_mode,
            Err(PrepareError::Configure(ConfigureError::UnknownMode { .. }))
        ),
        "{no_mode:?}"
    );
    assert_eq!(rig.kms.live_preparations(), 0);
}

/// m5a-tables 5.3 (2) "当ての途中の失敗": the second head's chain does not take its prepared
/// buffer; the heads are driven again as they were (new chains).
#[test]
fn a_head_refused_while_applied_brings_the_heads_back() {
    let mut rig = Rig::two_driven();
    rig.kms.refuse_prepared_chains(dp4().0);
    let before = rig.driven();
    let steps = [
        KmsStep::Disable(hdmi()),
        enable(hdmi(), fhd()),
        enable(dp4(), fhd()),
    ];

    let mut configuration = rig.configuration();
    let prepared = configuration
        .prepare_tested(&candidate(&steps))
        .expect("KMS takes it");
    let failed = configuration.apply(prepared);

    assert!(
        matches!(
            failed,
            Err(ApplyError::Failed { head, stage: ApplyStage::Chain, .. }) if head == dp4()
        ),
        "{failed:?}"
    );
    assert_eq!(rig.driven(), before, "driven as they were");
    assert!(rig.holder.calls.contains(&Held::RollingBack));
    assert_eq!(rig.kms.live_preparations(), 0);
}

/// A head's first frame refused while applied: its stage.
#[test]
fn a_first_frame_refused_while_applied_is_its_stage() {
    let mut rig = Rig::two_driven();
    rig.holder.refused_frames.insert(dp4());
    let before = rig.driven();

    let mut configuration = rig.configuration();
    let prepared = configuration
        .prepare_tested(&candidate(&[enable(dp4(), fhd())]))
        .expect("KMS takes it");
    let failed = configuration.apply(prepared);

    assert!(
        matches!(
            failed,
            Err(ApplyError::Failed { head, stage: ApplyStage::FirstFrame, .. }) if head == dp4()
        ),
        "{failed:?}"
    );
    assert_eq!(rig.driven(), before);
}

/// m5a-tables 5.3 (2) "戻しの失敗": the head turned off cannot be driven again either; it is
/// named, and off.
#[test]
fn a_rollback_kms_refuses_names_the_heads_left_off() {
    let mut rig = Rig::two_driven();
    rig.kms.refuse_prepared_chains(dp4().0);
    rig.kms.refuse_chains(hdmi().0, ScanoutModifiers::Explicit);
    rig.kms.refuse_chains(hdmi().0, ScanoutModifiers::Implicit);

    let mut configuration = rig.configuration();
    let prepared = configuration
        .prepare_tested(&candidate(&[
            KmsStep::Disable(hdmi()),
            enable(dp4(), fhd()),
        ]))
        .expect("KMS takes it");
    let failed = configuration.apply(prepared);

    match failed {
        Err(ApplyError::RollbackFailed {
            head, stage, off, ..
        }) => {
            assert_eq!(head, dp4());
            assert_eq!(stage, ApplyStage::Chain);
            assert_eq!(off, [hdmi()]);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(rig.driven().keys().copied().collect::<Vec<_>>(), [dp2()]);
}

/// The heads a configuration does not change are kept in its end state as they are: they
/// count in its TEST (here the device's lit CRTCs), and nothing is written to them.
#[test]
fn the_heads_no_step_changes_count_in_the_test() {
    let mut rig = Rig::two_driven();
    rig.kms
        .refuse_configurations(ConfigRefusal::LitCrtcs { max: 2 });

    let mut configuration = rig.configuration();
    let prepared = configuration
        .prepare(&candidate(&[enable(dp4(), fhd())]))
        .expect("prepared");
    let end = prepared.end_state();
    let refused = configuration.test(&prepared);

    assert_eq!(end.kept.len(), 2, "{end:?}");
    assert!(
        matches!(refused, Err(TestError::Refused { .. })),
        "three CRTCs lit: {refused:?}"
    );
}

/// Counted memfd buffers.
#[derive(Debug, Default)]
struct Counted {
    memfd: MemfdAllocator,
    made: Rc<Cell<usize>>,
}

impl Allocator for Counted {
    type Buffer = Dmabuf;
    type Error = std::io::Error;

    fn create_buffer(
        &mut self,
        width: u32,
        height: u32,
        fourcc: Fourcc,
        modifiers: &[Modifier],
    ) -> Result<Dmabuf, std::io::Error> {
        self.made.set(self.made.get() + 1);
        self.memfd.create_buffer(width, height, fourcc, modifiers)
    }
}

/// A chain on DP-2 whose allocator holds `first`, made as `KmsScanout::from_prepared`
/// makes it (its TEST acquires `first`).
fn chain_of(
    first: Dmabuf,
    made: &Rc<Cell<usize>>,
) -> (Output, FakeScanout<PreparedFirst<Counted>>) {
    let output = Output::new(
        "prepared".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "test".into(),
            serial_number: String::new(),
        },
    );
    output.change_current_state(
        Some(OutputMode {
            size: (3840, 2160).into(),
            refresh: 60_000,
        }),
        None,
        None,
        None,
    );
    let counted = Counted {
        memfd: MemfdAllocator::new(),
        made: Rc::clone(made),
    };
    let format = first.format();
    let allocator = PreparedFirst::holding(counted, first);
    let handed = allocator.handed();
    let mut chain = FakeScanout::new(
        &output,
        allocator,
        a770_scanout_formats(),
        TtyJournal::new(),
        DeviceState::new(),
    );
    chain
        .test_first_buffer(format, handed)
        .expect("the chain's TEST takes the prepared buffer");
    (output, chain)
}

fn black() -> SolidColorRenderElement {
    SolidColorRenderElement::new(
        Id::new(),
        Rectangle::from_size((3840, 2160).into()),
        CommitCounter::default(),
        Color32F::new(0.0, 0.0, 0.0, 1.0),
        Kind::Unspecified,
    )
}

fn prepared_buffer() -> Dmabuf {
    MemfdAllocator::new()
        .create_buffer(3840, 2160, Fourcc::Xrgb8888, &[I915_4_TILED_DG2_RC_CCS])
        .expect("a memfd buffer")
}

/// m5a-plan X1's L2 "当てたチェーンが準備した形式と修飾子を使う", as P3.md 7 strengthens it:
/// the first frame is the prepared buffer itself, and the apply allocates nothing.
#[test]
fn the_first_frame_is_the_prepared_buffer_and_the_apply_allocates_nothing() {
    let made = Rc::new(Cell::new(0));
    let first = prepared_buffer();
    let (_output, mut chain) = chain_of(first.clone(), &made);
    let mut renderer = RecordingRenderer::new();

    let (drawn, log) = capture(|| {
        chain
            .draw(&mut renderer, &[black()], PlaneFlags::COMPOSITE)
            .expect("drawn")
    });
    chain.queue().expect("queued");
    chain.flipped().expect("flipped");

    assert!(drawn.rendered);
    assert_eq!(chain.on_screen(), Some(first), "the first frame's buffer");
    assert_eq!(made.get(), 0, "nothing allocated");
    assert!(log.at_or_above(Level::WARN).is_empty(), "{log:?}");
}

/// P3-3 of cp-m5a-p-review: the first draw fails, which drops the swapchain's buffers; the
/// next frame is on another buffer (of the same format), and that is logged.
#[test]
fn a_failed_first_draw_leaves_the_first_frame_on_another_buffer_and_warns() {
    let made = Rc::new(Cell::new(0));
    let first = prepared_buffer();
    let (_output, mut chain) = chain_of(first.clone(), &made);
    let mut renderer = RecordingRenderer::new();
    chain.fail_next_draw(DrawFailure::Render);

    let (_, log) = capture(|| {
        chain
            .draw(&mut renderer, &[black()], PlaneFlags::COMPOSITE)
            .expect_err("the injected failure");
        chain
            .draw(&mut renderer, &[black()], PlaneFlags::COMPOSITE)
            .expect("drawn");
        chain.queue().expect("queued");
        chain.flipped().expect("flipped");
    });

    let drawn = chain.on_screen().expect("a swapchain buffer");
    assert_ne!(drawn, first);
    assert_eq!(drawn.format(), first.format());
    assert_eq!(made.get(), 1);
    let warned = log.lines("the first frame is not on the buffer the configuration TESTed");
    assert_eq!(warned.len(), 1, "{log:?}");
    assert_eq!(warned[0].level, Level::WARN);
}

/// The heads each drive is on, as the configurator says (the holder agrees).
fn lit(rig: &Rig) -> Vec<HeadId> {
    rig.driven().keys().copied().collect()
}

/// m5a-plan X2 (3 の 22) "断られた構成で modeset 0 と前の構成のまま": a change asked for while
/// kokeWM runs (kokectl, a reload) that KMS refuses as a whole is answered with the refusal:
/// nothing is turned off, no chain is made, and what was prepared is let go.
#[test]
fn a_refused_configuration_is_answered_and_changes_nothing() {
    let mut rig = Rig::two_driven();
    rig.kms
        .refuse_configurations(ConfigRefusal::PixelRate { max_mpixels: 1300 });
    let before = rig.driven();

    let refused = rig.configuration().arbitrate(
        &candidate(&[enable(dp2(), uhd_144()), enable(dp4(), fhd())]),
        OnRefusedTest::Refuse,
    );

    assert!(
        matches!(&refused, Err(ConfigureError::TestRefused { reason }) if reason.contains("refused")),
        "{refused:?}"
    );
    assert!(rig.modesets().is_empty(), "{:?}", rig.modesets());
    assert!(rig.holder.calls.is_empty(), "no head let go");
    assert_eq!(rig.driven(), before);
    assert_eq!(rig.kms.live_preparations(), 0);
    assert!(!rig.tests().is_empty());
}

/// The desk with DP-2 and HDMI-A-2 driven, where KMS refuses the clear-color modifier in
/// the TEST and cannot make the framebuffer of the next buffers (RC_CCS without clear
/// color): once refused, the configuration cannot be prepared again.
fn refused_then_unprepared() -> Rig {
    let mut rig = Rig::two_driven();
    rig.kms
        .refuse_configurations(ConfigRefusal::Modifier(I915_4_TILED_DG2_RC_CCS_CC));
    rig.kms.refuse_framebuffers_of(I915_4_TILED_DG2_RC_CCS);
    rig
}

/// DP-2 at 144 Hz with DP-4 lit, which `refused_then_unprepared` refuses.
fn dp2_fast_with_dp4() -> CandidateConfig {
    candidate(&[enable(dp2(), uhd_144()), enable(dp4(), fhd())])
}

/// cp-m5a-4 G2-1: a refusal stays the answer when the next buffers cannot be prepared after
/// it; it is not a configuration that could not be TESTed.
#[test]
fn a_refusal_stays_when_the_next_buffers_cannot_be_prepared() {
    let mut rig = refused_then_unprepared();

    let (refused, log) = capture(|| rig.configuration().prepare_tested(&dp2_fast_with_dp4()));

    assert!(
        matches!(
            refused,
            Err(NotPrepared::Test(TestError::Refused {
                errno: Errno::INVAL
            }))
        ),
        "{refused:?}"
    );
    let warned =
        log.lines("cannot prepare or TEST an alternative after KMS refused the configuration");
    assert_eq!(warned.len(), 1, "{log:?}");
    assert_eq!(warned[0].level, Level::WARN);
    assert_eq!(rig.kms.live_preparations(), 0);
}

/// m5a-plan X2 (3 の 22) "断られた構成で modeset 0 と前の構成のまま", cp-m5a-4 G2-1: a change
/// asked for while kokeWM runs that KMS refuses, after which the next buffers cannot be
/// prepared, is answered with the refusal and changes nothing; at the start it is the
/// refused TEST's WARN, not the untested one.
#[test]
fn a_refused_configuration_stays_refused_when_the_next_buffers_cannot_be_prepared() {
    let mut rig = refused_then_unprepared();
    let before = rig.driven();

    let refused = rig
        .configuration()
        .arbitrate(&dp2_fast_with_dp4(), OnRefusedTest::Refuse);

    assert!(
        matches!(&refused, Err(ConfigureError::TestRefused { .. })),
        "{refused:?}"
    );
    assert!(rig.modesets().is_empty(), "{:?}", rig.modesets());
    assert!(rig.holder.calls.is_empty(), "no head let go");
    assert_eq!(rig.driven(), before);
    assert_eq!(rig.kms.live_preparations(), 0);
    assert_eq!(rig.tests(), [Some(Errno::INVAL)]);

    let mut start = refused_then_unprepared();
    let (_, log) = capture(|| {
        start
            .configuration()
            .arbitrate(&dp2_fast_with_dp4(), OnRefusedTest::HeadByHead)
    });
    let warned = log.lines("KMS refused the configuration's TEST; driving the heads one at a time");
    assert_eq!(warned.len(), 1, "{log:?}");
    assert_eq!(warned[0].level, Level::WARN);
    assert!(log.lines(UNTESTED).is_empty(), "{log:?}");
}

/// m5a-plan X2 "通った構成は今の順で当たる": the TEST comes before anything is turned off;
/// then the heads the steps turn off or change go off, and each head is lit in the steps'
/// order, with the buffer the TEST tested.
#[test]
fn a_configuration_that_passes_is_applied_in_the_configurators_order() {
    let mut rig = Rig::two_driven();

    rig.configuration()
        .arbitrate(
            &candidate(&[
                KmsStep::Disable(hdmi()),
                enable(dp2(), uhd_144()),
                enable(dp4(), fhd()),
            ]),
            OnRefusedTest::Refuse,
        )
        .expect("applied");

    let (entries, calls) = rig.take();
    let chain = |head: HeadId, crtc| TtyEntry::CreateChain {
        connector: head.0,
        crtc,
        implicit: false,
    };
    assert_eq!(
        entries,
        [
            TtyEntry::TestConfiguration { refused: None },
            TtyEntry::CrtcOff(CRTCS[1]),
            TtyEntry::CrtcOff(CRTCS[0]),
            chain(dp2(), CRTCS[0]),
            chain(dp4(), CRTCS[2]),
        ]
    );
    assert_eq!(calls[..2], [Held::Released(hdmi()), Held::Released(dp2())]);
    assert!(matches!(calls[2], Held::Adopted(head, d) if head == dp2() && d.mode == uhd_144()));
    assert!(matches!(calls[3], Held::Adopted(head, _) if head == dp4()));
    assert_eq!(lit(&rig), [dp2(), dp4()]);
    assert_eq!(
        rig.kms.first_buffers().len(),
        2,
        "both chains start with the buffers the TEST tested"
    );
}

/// m5a-plan X2 "起動で断られても点けられる head は点く": at the start (or a hotplug, an
/// activation) a refused TEST is a WARN, and the heads are driven one at a time as before
/// M5a. KMS refuses DP-4 at its first frame there, which brings the heads back as they were
/// and names DP-4; the start then asks without DP-4 (`TtyApp::configure_wanted`), which the
/// TEST passes, and DP-2 and HDMI-A-2 light.
#[test]
fn a_start_kms_refuses_lights_the_heads_it_can() {
    let mut rig = Rig::desk();
    rig.kms
        .refuse_configurations(ConfigRefusal::LitCrtcs { max: 2 });
    rig.holder.refused_frames.insert(dp4());
    let all = [
        enable(dp2(), uhd()),
        enable(hdmi(), fhd()),
        enable(dp4(), fhd()),
    ];

    let (refused, log) = capture(|| {
        rig.configuration()
            .arbitrate(&candidate(&all), OnRefusedTest::HeadByHead)
    });
    let warned = log.lines("KMS refused the configuration's TEST; driving the heads one at a time");
    let without_dp4 = rig
        .configuration()
        .arbitrate(&candidate(&all[..2]), OnRefusedTest::HeadByHead);

    assert!(
        matches!(&refused, Err(ConfigureError::Refused { head, .. }) if *head == dp4()),
        "{refused:?}"
    );
    assert_eq!(warned.len(), 1, "{log:?}");
    assert_eq!(warned[0].level, Level::WARN);
    without_dp4.expect("DP-2 and HDMI-A-2 light");
    assert_eq!(lit(&rig), [dp2(), hdmi()]);
    assert_eq!(rig.tests().last(), Some(&None), "{:?}", rig.tests());
}

/// H1-5 (a) (judgment-log J-11490; W9): a head whose first frame fails for want of fds
/// while a TESTed configuration is applied brings the heads back as they were, and the
/// configuration answers that the head could not be lit for want of fds: a change asked for
/// at run time, and the start too, which does not ask again one at a time (the heads would
/// want the same fds); the head is adopted once.
#[test]
fn a_head_refused_for_want_of_fds_in_the_apply_is_answered_so() {
    for on_refused in [OnRefusedTest::Refuse, OnRefusedTest::HeadByHead] {
        let mut rig = Rig::two_driven();
        rig.holder.out_of_fds.insert(dp4());
        let before = rig.driven();

        let refused = rig.configuration().arbitrate(
            &candidate(&[enable(dp2(), uhd_144()), enable(dp4(), fhd())]),
            on_refused,
        );

        assert!(
            matches!(&refused, Err(ConfigureError::NotYet { head, reason })
                if *head == dp4() && reason.starts_with("its first frame: ")),
            "{on_refused:?}: {refused:?}"
        );
        assert_eq!(rig.driven(), before, "{on_refused:?}: driven as they were");
        let dp4_adopted = rig
            .holder
            .calls
            .iter()
            .filter(|call| matches!(call, Held::Adopted(head, _) if *head == dp4()))
            .count();
        assert_eq!(dp4_adopted, 1, "{on_refused:?}: {:?}", rig.holder.calls);
    }
}

/// W11 T1 (judgment-log J-12146 (1)): a head whose first frame fails for want of fds while a
/// TESTed configuration is applied, and that cannot be driven again as it was either, is
/// off; the configuration's failed rollback is told by the heads change as a head that could
/// not be lit, not as a head KMS refused, whatever `on_refused` says.
#[test]
fn a_rollback_that_fails_after_a_head_refused_for_want_of_fds_in_the_apply_is_told_as_such() {
    for on_refused in [OnRefusedTest::Refuse, OnRefusedTest::HeadByHead] {
        let mut rig = Rig::two_driven();
        rig.holder.out_of_fds.insert(dp2());

        let refused = rig
            .configuration()
            .arbitrate(&candidate(&[enable(dp2(), uhd_144())]), on_refused);

        let error = refused.expect_err("DP-2 is not lit");
        assert!(
            matches!(&error, ConfigureError::RollbackFailed { head, reason, off, .. }
                if *head == dp2() && reason.starts_with("its first frame: ") && *off == [dp2()]),
            "{on_refused:?}: {error:?}"
        );
        let outcome =
            HeadsChangeOutcome::from(ConfigureOutputsError::Modes(ControlError::Configure(error)));
        assert!(
            matches!(&outcome, HeadsChangeOutcome::RollbackFailed {
                cause: HeadsChangeFailure::NotYet { head, .. },
                off,
            } if *head == dp2() && *off == [dp2()]),
            "{on_refused:?}: {outcome:?}"
        );
    }
}

/// W11#6 (judgment-log J-12177): a head that could not be lit for another reason than KMS or
/// the want of fds (its scene could not be made: `ScanoutError::Render`), at the change and
/// again at its rollback, is not worded as a head KMS refused: the configuration's failed
/// rollback (kokectl's answer) and the heads change's cause say that it could not be lit,
/// with the reason; the heads left off are told as before.
#[test]
fn a_render_failure_is_not_worded_as_a_kms_refusal() {
    for on_refused in [OnRefusedTest::Refuse, OnRefusedTest::HeadByHead] {
        let mut rig = Rig::two_driven();
        rig.holder.unrendered.insert(dp2());

        let refused = rig
            .configuration()
            .arbitrate(&candidate(&[enable(dp2(), uhd_144())]), on_refused);

        let error = refused.expect_err("DP-2 is not lit");
        assert!(
            matches!(&error, ConfigureError::RollbackFailed { head, off, .. }
                if *head == dp2() && *off == [dp2()]),
            "{on_refused:?}: {error:?}"
        );
        let text = error.to_string();
        assert!(
            !text.contains("refused") && text.starts_with("HeadId(521) could not be lit: "),
            "{on_refused:?}: kokectl's answer: {text}"
        );
        assert!(
            text.contains("rendering failed: its scene: out of memory")
                && text.ends_with("; [HeadId(521)] could not be turned on again"),
            "{on_refused:?}: {text}"
        );
        let outcome =
            HeadsChangeOutcome::from(ConfigureOutputsError::Modes(ControlError::Configure(error)));
        let HeadsChangeOutcome::RollbackFailed { cause, off } = outcome else {
            panic!("{on_refused:?}: {outcome:?}");
        };
        let cause = cause.to_string();
        assert!(
            !cause.contains("KMS refused") && cause.starts_with("head 521 could not be lit: "),
            "{on_refused:?}: the heads change's cause: {cause}"
        );
        assert_eq!(off, [dp2()]);
    }
}

/// W11 T1: the apply's failed rollback after a head that could not be lit for want of fds
/// says so, with its stage and the heads left off.
#[test]
fn a_failed_rollback_after_a_head_refused_for_want_of_fds_in_the_apply_says_it_could_not_be_lit() {
    let mut rig = Rig::two_driven();
    rig.holder.out_of_fds.insert(dp2());

    let mut configuration = rig.configuration();
    let prepared = configuration
        .prepare_tested(&candidate(&[enable(dp2(), uhd_144())]))
        .expect("KMS takes it");
    let failed = configuration.apply(prepared);

    assert_eq!(
        failed.expect_err("DP-2 is not lit").to_string(),
        format!(
            "head {} could not be lit at its first frame: kokeWM is out of fds: the first frame \
             failed: Too many open files (os error 24); heads left off: [{:?}]",
            dp2().0,
            dp2()
        )
    );
}

/// A configuration that cannot be TESTed (the session paused) is applied head by head,
/// which answers as before M5a (the chains refuse the paused device), not as a refusal of
/// the TEST.
#[test]
fn a_configuration_that_cannot_be_tested_is_applied_head_by_head() {
    let mut rig = Rig::two_driven();
    rig.kms.pause();
    rig.order.paused();
    rig.take();

    let refused = rig
        .configuration()
        .arbitrate(&candidate(&[enable(dp4(), fhd())]), OnRefusedTest::Refuse);

    assert!(
        matches!(&refused, Err(ConfigureError::Refused { head, reason })
            if *head == dp4() && reason == "the DRM device is paused"),
        "{refused:?}"
    );
    assert!(rig.tests().is_empty(), "not tested");
}

/// Steps that change nothing (a disable of a head no one drives) are not TESTed.
#[test]
fn steps_that_change_nothing_are_not_tested() {
    let mut rig = Rig::two_driven();

    rig.configuration()
        .arbitrate(
            &candidate(&[KmsStep::Disable(dp4())]),
            OnRefusedTest::Refuse,
        )
        .expect("nothing to do");

    assert_eq!(rig.take(), (vec![], vec![]));
}

/// m5a-plan X2 "`kokectl output test` の答え": a configuration only TESTed names the buffer
/// each head would start with and changes nothing; one KMS refuses is the TEST's refusal.
#[test]
fn a_configuration_only_tested_changes_nothing() {
    let mut rig = Rig::two_driven();
    let before = rig.driven();
    let all = candidate(&[
        enable(dp2(), uhd()),
        enable(hdmi(), fhd()),
        enable(dp4(), fhd()),
    ]);

    let Rig {
        heads, kms, order, ..
    } = &mut rig;
    let passed = heads.test_only(kms, order, &all);
    kms.refuse_configurations(ConfigRefusal::LitCrtcs { max: 2 });
    let refused = heads.test_only(kms, order, &all);

    let passed = passed.expect("KMS takes the three heads");
    assert_eq!(
        passed.iter().map(|(head, _)| *head).collect::<Vec<_>>(),
        [dp2(), hdmi(), dp4()]
    );
    assert!(passed.iter().all(|(_, f)| f.code == Fourcc::Xrgb8888));
    assert!(
        matches!(refused, Err(NotPrepared::Test(TestError::Refused { .. }))),
        "{refused:?}"
    );
    assert!(rig.modesets().is_empty(), "{:?}", rig.modesets());
    assert!(rig.holder.calls.is_empty());
    assert_eq!(rig.driven(), before);
    assert_eq!(rig.kms.live_preparations(), 0);
}

/// A head KMS refuses while a TESTed configuration is applied (Smithay's own TEST of its
/// prepared buffer, here) brings the heads back as they were; a change asked for at run
/// time is answered with it, and the start asks again one at a time (a WARN), which may
/// light the head with its own chain.
#[test]
fn a_head_refused_in_the_apply_is_asked_again_one_at_a_time_at_the_start() {
    let all = [
        enable(dp2(), uhd()),
        enable(hdmi(), fhd()),
        enable(dp4(), fhd()),
    ];
    let mut run_time = Rig::desk();
    run_time.kms.refuse_prepared_chains(dp4().0);
    let mut start = Rig::desk();
    start.kms.refuse_prepared_chains(dp4().0);

    let refused = run_time
        .configuration()
        .arbitrate(&candidate(&all), OnRefusedTest::Refuse);
    let (lit_at_start, log) = capture(|| {
        start
            .configuration()
            .arbitrate(&candidate(&all), OnRefusedTest::HeadByHead)
    });

    assert!(
        matches!(&refused, Err(ConfigureError::Refused { head, reason })
            if *head == dp4() && reason.starts_with("making its chain")),
        "{refused:?}"
    );
    assert!(lit(&run_time).is_empty(), "back as they were");
    lit_at_start.expect("lit one at a time");
    assert!(
        start.holder.adopted_rolling_back.is_empty(),
        "the heads lit one at a time after the rollback are driven as wanted: {:?}",
        start.holder.adopted_rolling_back
    );
    assert_eq!(lit(&start), [dp2(), dp4(), hdmi()]);
    let warned = log
        .lines("KMS refused a head of the TESTed configuration; driving the heads one at a time");
    assert_eq!(warned.len(), 1, "{log:?}");
    assert_eq!(warned[0].level, Level::WARN);
}

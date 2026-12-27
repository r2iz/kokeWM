// SPDX-License-Identifier: GPL-3.0-or-later
//! The DRM presenter over the fake scanout chain, with the recording renderer and memfd
//! buffers (L2).

use std::collections::VecDeque;

use koke_geom::{OutputFrame, Point, Scale120, Size, Transform as GeomTransform};
use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind, RenderElement};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::utils::CommitCounter;
use smithay::backend::renderer::{Color32F, Frame as _, Renderer as _};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::{Physical, Rectangle, Transform};
use tracing::Level;

use super::{
    DrawnFrame, DrmPresenter, Fencing, InFence, Queued, QueuedFrame, ScanoutChain, ScanoutDepth,
    ScanoutError, refused_for_session,
};
use crate::drm_modifiers::I915_4_TILED;
use crate::elements::scene::{ScanoutTarget, SceneSnapshot, SceneWindow};
use crate::output::render_state::{FrameOutcome, OutputRenderState};
use crate::output::vrr::{ModesetVrr, VrrTry};
use crate::output::{
    CursorOutcome, FrameId, InvalidateReason, OutputPresenter, PlaneFlags, PlaneOutcome,
    PresentError, PresentOutcome, PresentRenderer, PresentedFrame, PrimaryOutcome, ScannedOut,
};
use crate::testkit::fake_scanout::{CommitFailure, FakePlanes, FakeScanout};
use crate::testkit::fake_scene::FakeOutputScene;
use crate::testkit::fixture::Fixture;
use crate::testkit::log_capture::{CapturedLog, capture};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{FenceKind, RecordingFramebuffer, RecordingRenderer};
use crate::testkit::scanout_elements::{ClientBuffers, PlaneElement};
use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

mod async_flip;
mod cursor_plane;
mod ramp;
mod vrr;

const W: i32 = 64;
const H: i32 = 48;
const RED: Color32F = Color32F::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Color32F = Color32F::new(0.0, 0.0, 1.0, 1.0);
const IMPLICIT_WARNING: &str =
    "IN_FENCE_FD is -1; the display waits for the frame's implicit write fence";
const NEEDS_SYNC_ERROR: &str = "needs_sync: KMS cannot take the frame's fence as IN_FENCE_FD";
/// How many presents an unchanged output may take to settle. A bound, so that a regression
/// that keeps an unchanged frame changed fails the test instead of spinning (and growing the
/// records) until memory runs out.
const SETTLE_FRAMES: usize = 8;

type Chain = FakeScanout<MemfdAllocator>;

/// The one list of scanout formats per depth, the opaque format first: `KmsScanout::new`
/// tries them in order, and `ScanoutFormat` (`set_format` and the fake) takes the first.
#[test]
fn each_depth_lists_its_formats_opaque_first() {
    assert_eq!(
        ScanoutDepth::Bits8.fourccs(),
        [Fourcc::Xrgb8888, Fourcc::Argb8888]
    );
    assert_eq!(
        ScanoutDepth::Bits10.fourccs(),
        [Fourcc::Xrgb2101010, Fourcc::Argb2101010]
    );
}

/// A chain's depth follows its scanout format: the 10-bit formats are `Bits10`, every
/// other one `Bits8`.
#[test]
fn the_depth_of_a_scanout_format() {
    for fourcc in ScanoutDepth::Bits10.fourccs() {
        assert_eq!(ScanoutDepth::of(fourcc), ScanoutDepth::Bits10, "{fourcc}");
    }
    for fourcc in [Fourcc::Xrgb8888, Fourcc::Argb8888, Fourcc::Xbgr8888] {
        assert_eq!(ScanoutDepth::of(fourcc), ScanoutDepth::Bits8, "{fourcc}");
    }
}

fn output() -> Output {
    let output = Output::new(
        "drm-test".into(),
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
            size: (W, H).into(),
            refresh: 60_000,
        }),
        Some(Transform::Normal),
        Some(Scale::Integer(1)),
        Some((0, 0).into()),
    );
    output
}

/// What the fake chain's renderer draws: XR24 LINEAR, and XR30 4-tiled or LINEAR.
fn render_formats() -> FormatSet {
    [
        (Fourcc::Xrgb8888, Modifier::Linear),
        (Fourcc::Xrgb2101010, I915_4_TILED),
        (Fourcc::Xrgb2101010, Modifier::Linear),
    ]
    .into_iter()
    .map(|(code, modifier)| Format { code, modifier })
    .collect()
}

/// The fake chain of `output`: linear XR24 memfd buffers, and XR30 ones after a switch.
fn chain(output: &Output, journal: &TtyJournal) -> Chain {
    FakeScanout::new(
        output,
        MemfdAllocator::new(),
        render_formats(),
        journal.clone(),
        DeviceState::new(),
    )
}

/// A solid part whose identity survives across frames.
struct Part {
    id: Id,
    geometry: Rectangle<i32, Physical>,
    commit: CommitCounter,
    color: Color32F,
}

impl Part {
    fn new(color: Color32F) -> Self {
        Self {
            id: Id::new(),
            geometry: Rectangle::new((8, 8).into(), (16, 16).into()),
            commit: CommitCounter::default(),
            color,
        }
    }

    fn recolor(&mut self) {
        self.color = if self.color == RED { BLUE } else { RED };
        self.commit.increment();
    }

    /// The part's element, which only the renderer shows.
    fn element(&self) -> PlaneElement {
        PlaneElement {
            id: self.id.clone(),
            geometry: self.geometry,
            commit: self.commit,
            color: self.color,
            kind: Kind::Unspecified,
            buffer: None,
        }
    }
}

/// A presenter on the fake chain of a 64x48 output, with its renderer and journal. Its
/// frames show its part, behind a cursor and a client's buffer covering the output when
/// those are set, with its flags (every element composited at first).
struct Rig {
    renderer: RecordingRenderer,
    presenter: DrmPresenter<Chain>,
    journal: TtyJournal,
    output: Output,
    part: Part,
    flags: PlaneFlags,
    cursor: Option<PlaneElement>,
    window: Option<PlaneElement>,
    buffers: ClientBuffers,
}

/// What the frames of a rig with planes leave to them ([`Rig::on_planes`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum OnPlanes {
    /// A cursor on the cursor plane.
    Cursor,
    /// A client's buffer covering the output, scanned out on the primary plane.
    Scanout,
}

impl Rig {
    fn new() -> Self {
        let output = output();
        let journal = TtyJournal::new();
        Self {
            renderer: RecordingRenderer::new(),
            presenter: DrmPresenter::new(chain(&output, &journal)),
            journal,
            output,
            part: Part::new(RED),
            flags: PlaneFlags::COMPOSITE,
            cursor: None,
            window: None,
            buffers: ClientBuffers::new(),
        }
    }

    /// A warm rig ([`Rig::warm`]) whose frames then show `planes` on their plane, presented
    /// until a present had nothing to show; the journal is then empty.
    fn on_planes(planes: OnPlanes) -> Self {
        let mut rig = Self::warm();
        match planes {
            OnPlanes::Cursor => {
                rig.chain().set_planes(FakePlanes {
                    cursor: true,
                    ..FakePlanes::default()
                });
                rig.flags.cursor = true;
                rig.cursor = Some(PlaneElement::new(
                    Kind::Cursor,
                    Rectangle::new((40, 4).into(), (8, 8).into()),
                    BLUE,
                ));
            }
            OnPlanes::Scanout => {
                rig.chain().set_planes(FakePlanes {
                    primary: true,
                    ..FakePlanes::default()
                });
                rig.flags.primary = true;
                let buffer = rig.buffers.buffer();
                rig.window = Some(PlaneElement::client(
                    Rectangle::from_size((W, H).into()),
                    buffer,
                ));
            }
        }
        rig.settle();
        rig
    }

    /// The change a frame of `planes` shows without GPU work: the cursor moves, or the client
    /// commits a new buffer.
    fn change_on_plane(&mut self, planes: OnPlanes) {
        match planes {
            OnPlanes::Cursor => {
                let cursor = self.cursor.as_mut().expect("a cursor");
                let dx = if cursor.geometry.loc.x > 40 { -1 } else { 1 };
                cursor.move_by(dx, 0);
            }
            OnPlanes::Scanout => {
                let buffer = self.buffers.buffer();
                self.window.as_mut().expect("a window").commit(buffer);
            }
        }
    }

    /// Presents and flips until a present has nothing to show; the journal is then empty.
    ///
    /// # Panics
    /// If the output has not settled within [`SETTLE_FRAMES`] presents.
    fn settle(&mut self) {
        for _ in 0..SETTLE_FRAMES {
            if self.present().expect("a frame") == PresentOutcome::Skipped {
                self.journal.take();
                return;
            }
            self.flip();
        }
        panic!("the output did not settle within {SETTLE_FRAMES} presents");
    }

    /// A rig in the steady state: its part was changed on two frames (so that both buffers
    /// in turn have known contents), then presented until a present had nothing to draw (as
    /// in Smithay, a buffer older than the last frame catches up on its damage once). The next
    /// change is drawn partially; the journal is then empty.
    ///
    /// # Panics
    /// If the output has not settled within [`SETTLE_FRAMES`] presents.
    fn warm() -> Self {
        let mut rig = Self::new();
        for _ in 0..2 {
            rig.part.recolor();
            rig.present().expect("a warm-up frame is queued");
            rig.flip();
        }
        rig.settle();
        rig
    }

    /// The next frame, drawn by the GPU after a frame the GPU drew: its id and point.
    fn next_drawn(&self) -> PresentedFrame {
        let last = self.presenter.last_queued().expect("a frame was queued");
        let point = last.frame.gpu_work.expect("the GPU drew the last frame");
        PresentedFrame {
            id: FrameId(last.frame.id.0 + 1),
            gpu_work: Some(point.next()),
        }
    }

    fn present(&mut self) -> Result<PresentOutcome, PresentError> {
        let part = self.part.element();
        let elements: Vec<PlaneElement> = [self.cursor.clone(), self.window.clone(), Some(part)]
            .into_iter()
            .flatten()
            .collect();
        self.presenter
            .present(&mut self.renderer, &elements, self.flags)
    }

    /// The pending flip happens.
    fn flip(&mut self) -> QueuedFrame {
        self.presenter
            .flipped()
            .expect("a flip never fails")
            .expect("a flip was pending")
    }

    fn chain(&mut self) -> &mut Chain {
        self.presenter.chain_mut()
    }
}

/// Frame `id` drawn by the GPU, completing at `point`.
fn drawn(id: u64, point: u64) -> Option<PresentedFrame> {
    Some(PresentedFrame {
        id: FrameId(id),
        gpu_work: Some(GpuPoint::new(point)),
    })
}

/// The scanout error inside a `PresentError::Kms`.
fn kms_error(e: &PresentError) -> &ScanoutError {
    match e {
        PresentError::Kms(inner) => inner
            .downcast_ref::<ScanoutError>()
            .unwrap_or_else(|| panic!("a KMS error that is not a scanout error: {inner}")),
        other => panic!("not a KMS error: {other:?}"),
    }
}

fn logged(log: &CapturedLog, level: Level, message: &str) -> usize {
    log.lines(message)
        .into_iter()
        .filter(|e| e.level == level)
        .count()
}

#[test]
fn an_unchanged_frame_is_skipped_and_not_queued() {
    let mut rig = Rig::warm();

    let outcome = rig.present().expect("an unchanged frame is no error");

    assert_eq!(outcome, PresentOutcome::Skipped);
    assert_eq!(rig.journal.take(), [TtyEntry::Draw { full: false }]);
    assert!(!rig.presenter.flip_pending());
}

#[test]
fn a_changed_frame_is_queued_with_its_point() {
    let mut rig = Rig::warm();
    let frame = rig.next_drawn();
    rig.part.recolor();

    let outcome = rig.present().expect("a changed frame is queued");

    assert_eq!(outcome.frame(), Some(frame));
    assert_eq!(
        rig.presenter.last_queued(),
        Some(QueuedFrame {
            frame,
            in_fence: InFence::Signaled,
            modeset: false,
            vrr: false,
            armed_async: false,
            requested_async: false,
            async_flip: false,
            async_reason: "not_armed",
        })
    );
    assert!(rig.presenter.flip_pending());
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: false },
            TtyEntry::Queue { modeset: false }
        ],
        "only the damage is drawn"
    );
}

#[test]
fn a_fence_signaled_at_queue_is_marked_signaled() {
    let mut rig = Rig::new();

    rig.present().expect("the frame is queued");

    let queued = rig.presenter.last_queued().expect("a queued frame");
    assert_eq!(queued.in_fence, InFence::Signaled);
    assert_eq!(
        rig.presenter.fencing(),
        Fencing::Unknown,
        "a signaled fence that cannot be exported says nothing about KMS"
    );
}

#[test]
fn a_pending_exportable_fence_is_marked_pending() {
    let mut rig = Rig::new();
    rig.renderer.set_fence_kind(FenceKind::Pipe);

    let outcome = rig.present().expect("the frame is queued");

    assert_eq!(outcome.frame(), drawn(1, 1));
    let queued = rig.presenter.last_queued().expect("a queued frame");
    assert_eq!(queued.in_fence, InFence::Pending);
    assert_eq!(rig.presenter.fencing(), Fencing::Supported);
}

/// The VkFence `None` case (plan 6): a pending fence whose export fails is queued anyway,
/// with IN_FENCE_FD -1, relying on the implicit write fence; a warning says so.
#[test]
fn a_pending_fence_that_exports_nothing_is_queued_as_implicit_with_a_warning() {
    let mut rig = Rig::new();
    rig.renderer.set_fence_kind(FenceKind::PendingExportFails);

    let (outcome, log) = capture(|| rig.present());

    assert_eq!(
        outcome.expect("the frame is still queued").frame(),
        drawn(1, 1)
    );
    let queued = rig.presenter.last_queued().expect("a queued frame");
    assert_eq!(queued.in_fence, InFence::Implicit);
    assert!(rig.presenter.flip_pending());
    assert_eq!(logged(&log, Level::WARN, IMPLICIT_WARNING), 1);
    assert_eq!(rig.presenter.fencing(), Fencing::Supported);

    rig.flip();
    rig.renderer.signal_fences();
    rig.part.recolor();
    let (_, log) = capture(|| rig.present().expect("queued"));
    assert_eq!(
        rig.presenter.last_queued().map(|q| q.in_fence),
        Some(InFence::Implicit)
    );
    assert_eq!(
        logged(&log, Level::WARN, IMPLICIT_WARNING),
        1,
        "each such frame warns"
    );
}

/// The implicit warning describes a commit: a frame that never reaches KMS writes none.
#[test]
fn a_pending_fence_that_exports_nothing_and_fails_to_queue_writes_no_implicit_warning() {
    let mut rig = Rig::new();
    rig.renderer.set_fence_kind(FenceKind::PendingExportFails);
    rig.chain().fail_next_queue(CommitFailure::Kms);

    let (result, log) = capture(|| rig.present());

    let err = result.expect_err("the queue fails");
    assert!(matches!(kms_error(&err), ScanoutError::Kms(_)), "{err:?}");
    assert_eq!(logged(&log, Level::WARN, IMPLICIT_WARNING), 0);
}

#[test]
fn needs_sync_with_a_pending_fence_marks_fencing_unsupported_and_forces_a_full_frame() {
    let mut rig = Rig::warm();
    rig.chain().set_fencing(false);
    rig.renderer.set_fence_kind(FenceKind::Pipe);
    rig.part.recolor();

    let (result, log) = capture(|| rig.present());

    assert!(
        matches!(result, Err(PresentError::NonExportableRenderFence)),
        "{result:?}"
    );
    assert_eq!(rig.presenter.fencing(), Fencing::Unsupported);
    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.journal.take(), [TtyEntry::Draw { full: false }]);
    assert_eq!(logged(&log, Level::ERROR, NEEDS_SYNC_ERROR), 1);

    rig.renderer.set_fence_kind(FenceKind::SignaledUnexportable);
    let outcome = rig.present().expect("a signaled frame needs no fence");

    assert!(matches!(outcome, PresentOutcome::Queued(..)));
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false }
        ],
        "the frame that never reached KMS is redrawn in full"
    );
}

/// A chain that returns what the test scripts: draw results the fake chain never produces.
#[derive(Debug, Default)]
struct ScriptedChain {
    draws: VecDeque<Result<DrawnFrame, ScanoutError>>,
    queued: usize,
    forgotten: usize,
    /// The depths `set_format` was called with, in order.
    formats: Vec<ScanoutDepth>,
}

impl ScanoutChain for ScriptedChain {
    fn draw<R, E>(
        &mut self,
        _r: &mut R,
        _elements: &[E],
        _flags: PlaneFlags,
    ) -> Result<DrawnFrame, ScanoutError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        self.draws.pop_front().expect("a scripted draw")
    }

    fn queue(&mut self) -> Result<Queued, ScanoutError> {
        self.queued += 1;
        Ok(Queued { modeset: false })
    }

    fn flipped(&mut self) -> Result<bool, ScanoutError> {
        Ok(false)
    }

    fn forget_contents(&mut self) {
        self.forgotten += 1;
    }

    fn resume(&mut self) -> Result<(), ScanoutError> {
        Ok(())
    }

    fn turn_off(&mut self) -> Result<(), ScanoutError> {
        Ok(())
    }

    fn abandon_flip(&mut self) -> Result<(), ScanoutError> {
        Ok(())
    }

    fn set_format(&mut self, depth: ScanoutDepth) -> Result<(), ScanoutError> {
        self.formats.push(depth);
        Ok(())
    }

    fn depth(&self) -> ScanoutDepth {
        self.formats.last().copied().unwrap_or(ScanoutDepth::Bits8)
    }

    fn swapchain_format(&self) -> Option<Format> {
        None
    }

    fn cursor_plane(&self) -> Option<koke_geom::Size<i32, koke_geom::OutputPhysical>> {
        None
    }

    fn follow(&mut self, _output: &Output) {}

    fn follows(&self, _output: &Output) -> bool {
        true
    }

    fn try_vrr(&mut self, _on: bool) -> Result<VrrTry, ScanoutError> {
        Ok(VrrTry::Refused)
    }

    fn next_vrr(&self) -> bool {
        false
    }

    fn vrr_change_pending(&self) -> bool {
        false
    }

    fn vrr_in_modeset(&mut self, _on: bool) -> Result<ModesetVrr, ScanoutError> {
        Ok(ModesetVrr::NoModeset)
    }
}

fn scripted(draw: Result<DrawnFrame, ScanoutError>) -> DrmPresenter<ScriptedChain> {
    DrmPresenter::new(ScriptedChain {
        draws: VecDeque::from([draw]),
        ..ScriptedChain::default()
    })
}

fn present_scripted(
    presenter: &mut DrmPresenter<ScriptedChain>,
) -> Result<PresentOutcome, PresentError> {
    presenter.present(
        &mut RecordingRenderer::new(),
        &[] as &[SolidColorRenderElement],
        PlaneFlags::COMPOSITE,
    )
}

/// A `VkFence` that completed between the submit and the queue still exports (a dup of a
/// signaled sync_file): the frame is signaled, not pending.
#[test]
fn an_exportable_fence_that_signaled_before_the_queue_is_marked_signaled() {
    let mut renderer = RecordingRenderer::new();
    renderer.set_fence_kind(FenceKind::Pipe);
    let sync = renderer
        .render(
            &mut RecordingFramebuffer::new((W, H).into()),
            (W, H).into(),
            Transform::Normal,
        )
        .expect("rendering never fails")
        .finish()
        .expect("finishing never fails");
    renderer.signal_fences();
    assert!(sync.is_reached() && sync.export().is_some());
    let mut presenter = scripted(Ok(DrawnFrame {
        changed: true,
        rendered: true,
        needs_sync: false,
        sync,
        planes: PlaneOutcome::default(),
    }));

    let outcome = present_scripted(&mut presenter).expect("the frame is queued");

    assert_eq!(outcome.frame(), drawn(1, 1));
    assert_eq!(
        presenter.last_queued().map(|q| q.in_fence),
        Some(InFence::Signaled)
    );
    assert_eq!(presenter.fencing(), Fencing::Supported);
}

#[test]
fn a_rendered_frame_without_a_gpu_point_is_a_render_error() {
    let mut presenter = scripted(Ok(DrawnFrame {
        changed: true,
        rendered: true,
        needs_sync: false,
        sync: SyncPoint::signaled(),
        planes: PlaneOutcome::default(),
    }));

    let result = present_scripted(&mut presenter);

    assert!(matches!(result, Err(PresentError::Render(_))), "{result:?}");
    assert_eq!(presenter.chain().queued, 0, "nothing is queued");
    assert_eq!(
        presenter.chain().forgotten,
        1,
        "the drawn contents are forgotten"
    );
    assert!(!presenter.flip_pending());
}

#[test]
fn a_queue_failure_is_a_kms_error_and_forces_a_full_frame() {
    let mut rig = Rig::warm();
    rig.chain().fail_next_queue(CommitFailure::Kms);
    rig.part.recolor();

    let err = rig.present().expect_err("the queue fails");

    assert!(matches!(kms_error(&err), ScanoutError::Kms(_)), "{err:?}");
    assert!(!refused_for_session(&err));
    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.presenter.flipped().expect("no error"), None);
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: false },
            TtyEntry::Queue { modeset: false }
        ]
    );

    let outcome = rig.present().expect("the retry is queued");

    assert!(matches!(outcome, PresentOutcome::Queued(..)));
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false }
        ]
    );
}

#[test]
fn a_refusal_for_a_lost_master_is_the_session_going_away() {
    let mut rig = Rig::warm();
    rig.chain().fail_next_queue(CommitFailure::NotMaster);
    rig.part.recolor();

    let err = rig.present().expect_err("KMS refuses the commit");

    assert!(
        matches!(kms_error(&err), ScanoutError::NotMaster),
        "{err:?}"
    );
    assert!(refused_for_session(&err));
    assert!(!rig.presenter.flip_pending());
}

#[test]
fn exhaustion_is_swapchain_exhausted() {
    let mut presenter = scripted(Err(ScanoutError::Exhausted));

    let result = present_scripted(&mut presenter);

    assert!(
        matches!(result, Err(PresentError::SwapchainExhausted)),
        "{result:?}"
    );
    assert_eq!(presenter.chain().queued, 0);
    assert!(!presenter.flip_pending());
}

#[test]
fn an_inactive_device_is_the_session_going_away() {
    let mut rig = Rig::warm();
    rig.chain().set_active(false);
    rig.part.recolor();

    let err = rig.present().expect_err("a paused device draws nothing");

    assert!(matches!(kms_error(&err), ScanoutError::Inactive), "{err:?}");
    assert!(refused_for_session(&err));
    assert_eq!(rig.journal.take(), [TtyEntry::Draw { full: false }]);

    rig.chain().set_active(true);
    rig.chain().fail_next_queue(CommitFailure::Inactive);
    let err = rig
        .present()
        .expect_err("the device was paused before the commit");

    assert!(matches!(kms_error(&err), ScanoutError::Inactive), "{err:?}");
    assert!(refused_for_session(&err));
    assert!(!refused_for_session(&PresentError::Render("x".into())));
    assert!(!refused_for_session(&PresentError::Kms("x".into())));
}

#[test]
fn presenting_while_a_flip_is_pending_is_refused() {
    let mut rig = Rig::warm();
    rig.part.recolor();
    rig.present().expect("queued");
    rig.journal.take();
    rig.part.recolor();

    let (result, log) = capture(|| rig.present());

    let err = result.expect_err("a flip is pending");
    assert!(
        matches!(kms_error(&err), ScanoutError::FlipPending),
        "{err:?}"
    );
    assert!(!refused_for_session(&err));
    assert!(rig.journal.take().is_empty(), "refused before drawing");
    assert_eq!(
        logged(&log, Level::ERROR, "present while a flip is pending"),
        1
    );
    assert!(rig.presenter.flip_pending(), "the pending flip is kept");
}

#[test]
fn flipped_reports_the_queued_frame_once() {
    let mut rig = Rig::new();
    rig.present().expect("queued");
    let queued = rig.presenter.last_queued();

    let first = rig.presenter.flipped().expect("no error");
    let (second, log) = capture(|| rig.presenter.flipped().expect("no error"));

    assert_eq!(first, queued);
    assert_eq!(second, None, "a stale vblank");
    assert_eq!(logged(&log, Level::DEBUG, "stale vblank"), 1);
    assert!(!rig.presenter.flip_pending());
    assert_eq!(
        rig.presenter.last_queued(),
        queued,
        "the last frame is kept"
    );
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true },
            TtyEntry::Flip
        ]
    );
}

#[test]
fn a_modeset_queue_is_reported_as_modeset() {
    let mut rig = Rig::new();

    rig.present().expect("queued");
    let first = rig.flip();
    rig.part.recolor();
    rig.present().expect("queued");
    let second = rig.flip();

    assert!(first.modeset, "the first commit sets the mode");
    assert!(!second.modeset);
    assert_eq!(
        rig.chain().queued(),
        [Queued { modeset: true }, Queued { modeset: false }]
    );
}

#[test]
fn resume_resets_the_state_and_keeps_waiting_for_a_pending_flip() {
    let mut rig = Rig::warm();
    rig.part.recolor();
    rig.present().expect("queued");
    let before_pause = rig.presenter.last_queued();
    rig.journal.take();
    // The session comes back: its activation turned every output off.
    rig.chain().turn_outputs_off();

    let (resumed, log) = capture(|| rig.presenter.resume());

    resumed.expect("the chain resumes");
    assert_eq!(rig.journal.take(), [TtyEntry::ChainResume]);
    assert!(rig.presenter.flip_pending(), "the flip is not retired here");
    assert_eq!(
        logged(
            &log,
            Level::WARN,
            "a flip queued before the pause is still pending"
        ),
        1
    );
    rig.part.recolor();
    let err = rig.present().expect_err("still waiting for the flip");
    assert!(matches!(kms_error(&err), ScanoutError::FlipPending));

    assert_eq!(rig.presenter.flipped().expect("no error"), before_pause);
    rig.present().expect("queued after the flip");

    assert_eq!(
        rig.presenter.last_queued().map(|q| q.modeset),
        Some(true),
        "the first commit after the activation is a modeset"
    );
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Flip,
            TtyEntry::Draw { full: false },
            TtyEntry::Queue { modeset: true }
        ]
    );
}

/// m2-plan 3.26 (O5): the CRTC is turned off only while no flip is pending (the blocking
/// modeset that turns it off never races a flip, as the color switch's never does); while
/// one is, it is refused without touching the chain. Shown again after `resume`, the output
/// is a modeset.
#[test]
fn turning_off_waits_for_the_pending_flip_and_the_next_commit_is_a_modeset() {
    let mut rig = Rig::warm();
    rig.part.recolor();
    rig.present().expect("queued");
    rig.journal.take();

    let pending = rig.presenter.turn_off();

    assert!(
        matches!(pending, Err(ScanoutError::FlipPending)),
        "{pending:?}"
    );
    assert!(rig.journal.take().is_empty(), "the chain is not touched");
    rig.flip();
    rig.presenter.turn_off().expect("turned off");
    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.journal.take(), [TtyEntry::Flip, TtyEntry::TurnOff]);

    rig.presenter.resume().expect("resumed");
    rig.presenter.reset_buffer_ages();
    rig.present().expect("queued");
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true }
        ]
    );
}

/// m2-plan 3.27 (O6): the flip pending across a suspend whose event does not come is given
/// up: the presenter hands its frame back and waits for no flip, so the next frame is
/// queued; a late event of it is then a stale vblank. Without a pending flip the chain is
/// not touched.
#[test]
fn an_abandoned_flip_frees_the_presenter_for_the_next_frame() {
    let mut rig = Rig::warm();
    assert_eq!(rig.presenter.abandon_flip().expect("no error"), None);
    assert!(rig.journal.take().is_empty(), "the chain is not touched");
    rig.part.recolor();
    let queued = rig.present().expect("queued");
    rig.journal.take();

    let abandoned = rig
        .presenter
        .abandon_flip()
        .expect("no error")
        .expect("the pending frame");

    assert_eq!(queued.frame(), Some(abandoned.frame));
    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.journal.take(), [TtyEntry::AbandonFlip]);
    assert_eq!(
        rig.presenter.flipped().expect("no error"),
        None,
        "its late event is stale"
    );
    rig.part.recolor();
    rig.present().expect("the next frame is queued");
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: false },
            TtyEntry::Queue { modeset: false }
        ]
    );
}

#[test]
fn reset_buffer_ages_forgets_the_contents() {
    let mut rig = Rig::warm();

    rig.presenter.reset_buffer_ages();
    let outcome = rig.present().expect("queued");

    assert!(matches!(outcome, PresentOutcome::Queued(..)));
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false }
        ]
    );
}

#[test]
fn set_format_switches_the_depth_and_the_next_frame_is_drawn_in_full() {
    let mut rig = Rig::warm();
    assert_eq!(rig.presenter.depth(), ScanoutDepth::Bits8);

    rig.presenter
        .set_format(ScanoutDepth::Bits10)
        .expect("the renderer draws XR30");
    assert_eq!(rig.presenter.depth(), ScanoutDepth::Bits10);
    let outcome = rig.present().expect("queued");

    assert!(matches!(outcome, PresentOutcome::Queued(..)));
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::SetFormat(ScanoutDepth::Bits10),
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false }
        ],
        "the unchanged output is drawn in full into the new buffers"
    );
    assert_eq!(
        rig.chain().format(),
        (Fourcc::Xrgb2101010, vec![I915_4_TILED, Modifier::Linear]),
        "the render formats' modifiers for XR30"
    );
}

#[test]
fn set_format_while_a_flip_is_pending_is_refused_and_touches_nothing() {
    let mut rig = Rig::warm();
    rig.part.recolor();
    rig.present().expect("queued");
    rig.journal.take();

    let refused = rig.presenter.set_format(ScanoutDepth::Bits10);

    assert!(
        matches!(refused, Err(ScanoutError::FlipPending)),
        "{refused:?}"
    );
    assert!(rig.journal.take().is_empty(), "the chain was not asked");
    assert!(rig.presenter.flip_pending(), "the pending flip is kept");
    assert_eq!(rig.chain().format().0, Fourcc::Xrgb8888);
    rig.flip();
    rig.part.recolor();
    rig.present().expect("queued");
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Flip,
            TtyEntry::Draw { full: false },
            TtyEntry::Queue { modeset: false }
        ],
        "the buffers keep their ages"
    );
}

/// The ages are reset whatever the chain answered: also a refused switch, which keeps the
/// old buffers, is followed by a full frame.
#[test]
fn a_refused_set_format_keeps_the_depth_and_the_next_frame_is_drawn_in_full() {
    let mut rig = Rig::warm();
    rig.chain().fail_next_set_format(CommitFailure::Kms);

    let refused = rig.presenter.set_format(ScanoutDepth::Bits10);
    rig.part.recolor();
    rig.present().expect("queued");

    assert!(matches!(refused, Err(ScanoutError::Kms(_))), "{refused:?}");
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::SetFormat(ScanoutDepth::Bits10),
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false }
        ]
    );
    assert_eq!(rig.chain().format().0, Fourcc::Xrgb8888);
    assert_eq!(rig.presenter.depth(), ScanoutDepth::Bits8);
}

#[test]
fn set_format_resets_the_buffer_ages_after_the_chain_switched() {
    let mut presenter = DrmPresenter::new(ScriptedChain::default());

    presenter
        .set_format(ScanoutDepth::Bits10)
        .expect("the scripted chain takes any depth");

    assert_eq!(presenter.chain().formats, [ScanoutDepth::Bits10]);
    assert_eq!(presenter.chain().forgotten, 1);
}

#[test]
fn when_idle_calls_f_only_while_no_flip_is_pending() {
    let mut rig = Rig::new();
    let mut calls = 0;

    let idle = rig.presenter.when_idle(|| {
        calls += 1;
        "applied"
    });
    rig.present().expect("queued");
    rig.journal.take();
    let pending = rig.presenter.when_idle(|| calls += 1);

    assert!(matches!(idle, Ok("applied")), "{idle:?}");
    assert!(
        matches!(pending, Err(ScanoutError::FlipPending)),
        "{pending:?}"
    );
    assert_eq!(calls, 1, "not called while the flip is pending");
    assert!(rig.journal.take().is_empty(), "the chain was not touched");
    assert!(rig.presenter.flip_pending());

    rig.flip();
    rig.presenter
        .when_idle(|| calls += 1)
        .expect("idle after the flip");
    assert_eq!(calls, 2);
}

#[test]
fn follows_only_the_output_it_was_built_from() {
    let rig = Rig::new();

    assert!(rig.presenter.follows(&rig.output));
    assert!(!rig.presenter.follows(&output()));
}

type State = OutputRenderState<FakeOutputScene, DrmPresenter<Chain>>;

/// A render state of a 64x48 output at scale 1 on the fake chain.
fn state(journal: &TtyJournal) -> State {
    let frame = OutputFrame::new(
        Point::new(0, 0),
        Size::new(W, H).expect("a valid size"),
        Scale120::from_wire(120).expect("a valid scale"),
        GeomTransform::Normal,
    )
    .expect("a valid output frame");
    OutputRenderState::new(
        output(),
        frame,
        FakeOutputScene::new(Size::new(W, H).expect("a valid size")),
        |output| DrmPresenter::new(chain(output, journal)),
    )
}

#[test]
fn a_non_exportable_fence_holds_the_client_buffers_until_the_latest_point() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    fixture
        .map_toplevel(&mut client)
        .expect("a mapped toplevel");
    let window = fixture
        .state()
        .windows()
        .iter()
        .map(|(_, record)| record.window().clone())
        .next()
        .expect("one window");
    let snapshot = SceneSnapshot {
        windows: vec![SceneWindow {
            window,
            loc: Point::new(4.0, 2.0),
            decoration: None,
            visual: None,
            layer: None,
            crossfade: None,
        }],
        ..SceneSnapshot::default()
    };
    let journal = TtyJournal::new();
    let mut state = state(&journal);
    let mut renderer = RecordingRenderer::new();
    state.presenter_mut().chain_mut().set_fencing(false);
    renderer.set_fence_kind(FenceKind::Pipe);

    let err = state
        .present(&mut renderer, &snapshot, PlaneFlags::COMPOSITE)
        .expect_err("KMS cannot take the pending fence");

    assert!(
        matches!(err.error, PresentError::NonExportableRenderFence),
        "{err:?}"
    );
    assert_eq!(err.client_buffers.len(), 1, "the window's one buffer");
    let latest = GpuPoint::new(7);
    assert_eq!(err.hold_point(latest), Some(latest));
}

/// What the planes took reaches the render state's outcome: a client's window on an overlay
/// plane, with the window's buffer.
#[test]
fn the_render_state_hands_on_what_the_planes_took() {
    let mut fixture = Fixture::new().expect("a fixture");
    let mut client = fixture.connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    fixture.roundtrip(&mut client).expect("configured");
    let plane =
        rustix::fs::memfd_create("planes", rustix::fs::MemfdFlags::CLOEXEC).expect("a memfd");
    rustix::fs::ftruncate(&plane, crate::testkit::client::DMABUF_PLANE_LEN).expect("its size");
    let buffer = client
        .create_dmabuf(plane, crate::testkit::client::DmabufCreate::Immediate)
        .expect("a dmabuf");
    client
        .ack_configure_and_attach_buffer(toplevel, buffer)
        .expect("the buffer commit");
    fixture.roundtrip(&mut client).expect("a roundtrip");
    fixture.settle(&mut [&mut client]).expect("settled");
    let window = fixture
        .state()
        .windows()
        .iter()
        .map(|(_, record)| record.window().clone())
        .next()
        .expect("one window");
    let surface = window.toplevel().expect("a toplevel").wl_surface().clone();
    // A dmabuf window offered to the planes (the plane policy's candidate).
    let snapshot = SceneSnapshot {
        windows: vec![SceneWindow {
            window,
            loc: Point::new(4.0, 2.0),
            decoration: None,
            visual: None,
            layer: None,
            crossfade: None,
        }],
        scanout: Some(ScanoutTarget::new(surface)),
        ..SceneSnapshot::default()
    };
    let journal = TtyJournal::new();
    let mut state = state(&journal);
    state.presenter_mut().chain_mut().set_planes(FakePlanes {
        overlays: 1,
        ..FakePlanes::default()
    });
    let overlay = PlaneFlags {
        overlay: true,
        ..PlaneFlags::COMPOSITE
    };

    let outcome = state
        .present(&mut RecordingRenderer::new(), &snapshot, overlay)
        .expect("presented");

    let FrameOutcome::Queued { planes, .. } = outcome else {
        panic!("queued: {outcome:?}");
    };
    assert_eq!(planes.primary, PrimaryOutcome::Composited);
    let [scanned] = planes.overlays.as_slice() else {
        panic!("one overlay: {planes:?}");
    };
    assert_eq!(
        state.presenter_mut().chain_mut().on_screen_scanned_out(),
        [],
        "not flipped yet"
    );
    state
        .presenter_mut()
        .flipped()
        .expect("no error")
        .expect("the flip");
    assert_eq!(
        state.presenter_mut().chain_mut().on_screen_scanned_out(),
        std::slice::from_ref(scanned)
    );
}

#[test]
fn session_resumed_invalidates_and_the_next_frame_is_full() {
    let journal = TtyJournal::new();
    let mut state = state(&journal);
    let mut renderer = RecordingRenderer::new();
    let empty = SceneSnapshot::default();
    let settled = (0..SETTLE_FRAMES).any(|_| {
        match state
            .present(&mut renderer, &empty, PlaneFlags::COMPOSITE)
            .expect("presented")
        {
            FrameOutcome::Skipped | FrameOutcome::Captured { .. } => true,
            FrameOutcome::Queued { .. } => {
                state
                    .presenter_mut()
                    .flipped()
                    .expect("no error")
                    .expect("a flip was pending");
                false
            }
        }
    });
    assert!(
        settled,
        "the output did not settle within {SETTLE_FRAMES} presents"
    );
    assert_eq!(
        journal.take().last(),
        Some(&TtyEntry::Draw { full: false }),
        "the steady state has nothing to draw"
    );

    // The session comes back: its activation turned every output off.
    state.presenter_mut().chain_mut().turn_outputs_off();
    state.presenter_mut().resume().expect("resumed");
    state.invalidate_render_state(InvalidateReason::SessionResumed);
    let outcome = state
        .present(&mut renderer, &empty, PlaneFlags::COMPOSITE)
        .expect("presented");

    assert!(matches!(outcome, FrameOutcome::Queued { .. }));
    assert_eq!(state.epoch().get(), 1);
    assert_eq!(
        journal.take(),
        [
            TtyEntry::ChainResume,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: true }
        ]
    );
}

/// B5 (ADR-021 decision 6): a device rebuild keeps the KMS chain: a flip queued before it
/// still completes with its frame, and the first frame of the new device is drawn in full
/// and queued without a modeset.
#[test]
fn a_device_rebuild_keeps_the_pending_flip_and_queues_no_modeset() {
    let journal = TtyJournal::new();
    let mut state = state(&journal);
    let mut old = RecordingRenderer::new();
    let mut part = Part::new(RED);
    let scene = |part: &Part| SceneSnapshot {
        overlays: vec![crate::elements::scene::SceneOverlay::Solid(
            crate::elements::scene::SceneSolid {
                key: crate::elements::scene::OverlayKey(1),
                rect: koke_geom::Rect::new(
                    Point::new(8.0, 8.0),
                    Size::new(16.0, 16.0).expect("a valid size"),
                )
                .expect("a rect"),
                color: part.color,
            },
        )],
        ..SceneSnapshot::default()
    };
    let first = state
        .present(&mut old, &scene(&part), PlaneFlags::COMPOSITE)
        .expect("the first frame");
    assert!(matches!(first, FrameOutcome::Queued { .. }), "{first:?}");
    state
        .presenter_mut()
        .flipped()
        .expect("no error")
        .expect("a flip was pending");
    part.recolor();
    let FrameOutcome::Queued { frame: before, .. } = state
        .present(&mut old, &scene(&part), PlaneFlags::COMPOSITE)
        .expect("the frame before the loss")
    else {
        panic!("the frame before the loss is submitted");
    };
    journal.take();

    state.rebuild_device(FakeOutputScene::new(Size::new(W, H).expect("a valid size")));

    assert!(journal.take().is_empty(), "the chain is not touched");
    assert!(state.presenter_mut().flip_pending(), "the flip is kept");
    let flipped = state
        .presenter_mut()
        .flipped()
        .expect("no error")
        .expect("the flip queued before the rebuild");
    assert_eq!(flipped.frame, before);
    let mut new = RecordingRenderer::new();
    let outcome = state
        .present(&mut new, &scene(&part), PlaneFlags::COMPOSITE)
        .expect("the first frame of the new device");
    assert!(
        matches!(outcome, FrameOutcome::Queued { .. }),
        "{outcome:?}"
    );
    assert_eq!(
        journal.take(),
        [
            TtyEntry::Flip,
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false }
        ]
    );
    assert_eq!(
        state.presenter_mut().chain_mut().queued(),
        [
            Queued { modeset: true },
            Queued { modeset: false },
            Queued { modeset: false }
        ]
    );
}

/// A frame the chain did not render (its planes changed) is queued without a GPU point, and
/// its fence is the one of nothing to wait for.
#[test]
fn an_unrendered_frame_is_queued_without_gpu_work() {
    let mut presenter = scripted(Ok(DrawnFrame {
        changed: true,
        rendered: false,
        needs_sync: true,
        sync: SyncPoint::signaled(),
        planes: PlaneOutcome::default(),
    }));

    let outcome = present_scripted(&mut presenter).expect("the frame is queued");

    let frame = PresentedFrame {
        id: FrameId(1),
        gpu_work: None,
    };
    assert_eq!(outcome.frame(), Some(frame));
    assert_eq!(
        presenter.last_queued(),
        Some(QueuedFrame {
            frame,
            in_fence: InFence::Signaled,
            modeset: false,
            vrr: false,
            armed_async: false,
            requested_async: false,
            async_flip: false,
            async_reason: "not_armed",
        })
    );
    assert_eq!(presenter.chain().queued, 1);
    assert_eq!(
        presenter.fencing(),
        Fencing::Unknown,
        "a frame without GPU work says nothing about KMS's fences"
    );
}

/// P0 (m5a-plan 4.10): a hundred frames that change only the cursor's plane, or show a
/// client buffer on the primary plane, on the real presenter: each is queued with the next
/// id and no GPU point, flips as itself, and the GPU is given no work.
fn a_hundred_frames_without_gpu_work(planes: OnPlanes) {
    let mut rig = Rig::on_planes(planes);
    let started = rig.renderer.frames().len();
    let before = rig.presenter.last_queued().expect("warm").frame.id;

    for n in 1..=100 {
        rig.change_on_plane(planes);
        let outcome = rig.present().expect("queued");

        let frame = PresentedFrame {
            id: FrameId(before.0 + n),
            gpu_work: None,
        };
        assert_eq!(outcome.frame(), Some(frame), "frame {n}");
        let PresentOutcome::Queued(_, taken) = outcome else {
            unreachable!("queued");
        };
        match planes {
            OnPlanes::Cursor => assert_eq!(taken.cursor, CursorOutcome::OnPlane),
            OnPlanes::Scanout => assert!(
                matches!(taken.primary, PrimaryOutcome::Scanout(_)),
                "{taken:?}"
            ),
        }
        assert_eq!(
            rig.presenter.last_queued(),
            Some(QueuedFrame {
                frame,
                in_fence: InFence::Signaled,
                modeset: false,
                vrr: false,
                armed_async: false,
                requested_async: false,
                async_flip: false,
                async_reason: "not_armed",
            })
        );
        assert_eq!(rig.flip().frame, frame, "frame {n} flips");
    }

    assert_eq!(rig.renderer.frames().len(), started, "no GPU work");
    let journal = rig.journal.take();
    assert_eq!(journal.len(), 300);
    assert!(
        journal.chunks(3).all(|entries| entries
            == [
                TtyEntry::Draw { full: false },
                TtyEntry::Queue { modeset: false },
                TtyEntry::Flip
            ]),
        "{journal:?}"
    );
}

#[test]
fn a_hundred_cursor_only_frames_are_queued_without_gpu_work() {
    a_hundred_frames_without_gpu_work(OnPlanes::Cursor);
}

#[test]
fn a_hundred_scanout_frames_are_queued_without_gpu_work() {
    a_hundred_frames_without_gpu_work(OnPlanes::Scanout);
}

/// Back to the GPU after frames without GPU work: the next frame is drawn by the GPU with
/// the next id; after a client buffer was scanned out it is drawn in full.
#[test]
fn the_gpu_draws_again_with_the_next_id_after_frames_without_gpu_work() {
    for (planes, full) in [(OnPlanes::Cursor, false), (OnPlanes::Scanout, true)] {
        let mut rig = Rig::on_planes(planes);
        rig.change_on_plane(planes);
        rig.present().expect("queued");
        let without = rig.flip().frame;
        assert_eq!(without.gpu_work, None, "{planes:?}");
        let gpu_frames = rig.renderer.frames().len();
        rig.window = None;
        rig.part.recolor();
        rig.journal.take();

        let outcome = rig.present().expect("queued");

        let frame = outcome.frame().expect("queued");
        assert_eq!(frame.id, FrameId(without.id.0 + 1), "{planes:?}");
        assert!(frame.gpu_work.is_some(), "{planes:?}");
        assert_eq!(rig.renderer.frames().len(), gpu_frames + 1, "{planes:?}");
        assert_eq!(
            rig.journal.take(),
            [TtyEntry::Draw { full }, TtyEntry::Queue { modeset: false }],
            "{planes:?}"
        );
    }
}

/// ADR-028 decision 7: each present hands the chain its frame's flags, and the frames a
/// device rebuild owes to the GPU ([`OutputPresenter::composite_next`]) composite every
/// element whatever their flags.
#[test]
fn each_present_hands_its_flags_to_the_chain() {
    let mut rig = Rig::new();
    let cursor_only = PlaneFlags {
        cursor: true,
        ..PlaneFlags::COMPOSITE
    };
    rig.flags = cursor_only;
    rig.present().expect("queued");
    rig.flip();
    rig.presenter.composite_next();
    rig.part.recolor();
    rig.present().expect("queued");
    rig.flip();
    rig.part.recolor();
    rig.present().expect("queued");

    assert_eq!(
        rig.chain().drawn_flags(),
        [cursor_only, PlaneFlags::COMPOSITE, cursor_only]
    );
}

/// What the planes took comes back beside the frame: a client buffer on the primary plane,
/// which is no GPU work, whose fence is signaled.
#[test]
fn a_present_returns_what_the_planes_took_beside_its_frame() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.change_on_plane(OnPlanes::Scanout);
    let window = rig.window.clone().expect("a window");

    let outcome = rig.present().expect("queued");

    let PresentOutcome::Queued(frame, planes) = outcome else {
        panic!("queued: {outcome:?}");
    };
    assert_eq!(frame.gpu_work, None);
    assert_eq!(
        planes.primary,
        PrimaryOutcome::Scanout(ScannedOut {
            id: window.id.clone(),
            buffer: window.buffer.clone().expect("a client buffer"),
        })
    );
    assert_eq!(
        rig.presenter.last_queued().map(|q| q.in_fence),
        Some(InFence::Signaled)
    );
}

/// The ids go on through what does not end the presenter: a resume, a depth change (the
/// color switch), DPMS off and on, an abandoned flip, a device rebuild's composited frame;
/// a refused queue takes no id.
#[test]
fn frame_ids_go_on_through_resume_color_dpms_abandon_and_rebuild() {
    let mut rig = Rig::new();
    let mut ids = Vec::new();
    let queue = |rig: &mut Rig| {
        rig.part.recolor();
        rig.present()
            .expect("queued")
            .frame()
            .expect("a changed frame is queued")
            .id
            .0
    };

    ids.push(queue(&mut rig));
    rig.flip();
    rig.chain().turn_outputs_off();
    rig.presenter.resume().expect("resumed");
    ids.push(queue(&mut rig));
    rig.flip();
    rig.presenter
        .set_format(ScanoutDepth::Bits10)
        .expect("a new depth");
    ids.push(queue(&mut rig));
    rig.flip();
    rig.presenter.turn_off().expect("turned off");
    rig.presenter.resume().expect("resumed");
    ids.push(queue(&mut rig));
    rig.presenter
        .abandon_flip()
        .expect("no error")
        .expect("abandoned");
    rig.chain().fail_next_queue(CommitFailure::Kms);
    rig.part.recolor();
    rig.present().expect_err("refused");
    ids.push(queue(&mut rig));
    rig.flip();
    rig.presenter.composite_next();
    ids.push(queue(&mut rig));

    assert_eq!(ids, [1, 2, 3, 4, 5, 6]);
}

/// ADR-028 decision 2: after a device rebuild the next frame is composited by the GPU, in
/// full, even where planes could show it; the frames after it may leave the GPU idle again.
#[test]
fn the_frame_after_composite_next_is_drawn_by_the_gpu_in_full() {
    let mut rig = Rig::on_planes(OnPlanes::Scanout);
    rig.change_on_plane(OnPlanes::Scanout);
    rig.present().expect("queued");
    let scanned_out = rig.flip().frame;
    assert_eq!(scanned_out.gpu_work, None);
    rig.journal.take();

    rig.presenter.composite_next();
    let composited = rig.present().expect("queued");

    let PresentOutcome::Queued(composited, planes) = composited else {
        panic!("the composited frame is queued: {composited:?}");
    };
    assert_eq!(composited.id, FrameId(scanned_out.id.0 + 1));
    assert!(composited.gpu_work.is_some(), "{composited:?}");
    assert_eq!(planes.primary, PrimaryOutcome::Composited);
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Draw { full: true },
            TtyEntry::Queue { modeset: false }
        ]
    );
    rig.flip();
    let after = rig.present().expect("queued");
    assert_eq!(
        after.frame(),
        Some(PresentedFrame {
            id: FrameId(composited.id.0 + 1),
            gpu_work: None,
        })
    );
}

/// The composited frame is owed until one is queued: a frame KMS refused does not pay it,
/// and the frame after the one queued has its own flags again.
#[test]
fn composite_next_holds_until_a_frame_drawn_by_the_gpu_is_queued() {
    let mut rig = Rig::on_planes(OnPlanes::Cursor);
    let flags = rig.flags;
    let drawn_before = rig.chain().drawn_flags().len();
    rig.presenter.composite_next();
    rig.chain().fail_next_queue(CommitFailure::Kms);
    rig.change_on_plane(OnPlanes::Cursor);
    rig.present().expect_err("refused");

    let outcome = rig.present().expect("queued");

    let frame = outcome.frame().expect("queued");
    assert!(frame.gpu_work.is_some(), "{frame:?}");
    rig.flip();
    rig.change_on_plane(OnPlanes::Cursor);
    rig.present().expect("queued");
    assert_eq!(
        rig.chain().drawn_flags()[drawn_before..],
        [PlaneFlags::COMPOSITE, PlaneFlags::COMPOSITE, flags],
        "paid once"
    );
}

/// DPMS off, the color switch's depth change and its connector write wait for the flip of
/// a frame without GPU work as for any other, and go on at its vblank.
#[test]
fn dpms_and_the_color_switch_wait_for_the_flip_of_a_frame_without_gpu_work() {
    let mut rig = Rig::on_planes(OnPlanes::Cursor);
    rig.change_on_plane(OnPlanes::Cursor);
    rig.present().expect("queued");
    rig.journal.take();

    assert!(matches!(
        rig.presenter.turn_off(),
        Err(ScanoutError::FlipPending)
    ));
    assert!(matches!(
        rig.presenter.set_format(ScanoutDepth::Bits10),
        Err(ScanoutError::FlipPending)
    ));
    assert!(matches!(
        rig.presenter.when_idle(|| ()),
        Err(ScanoutError::FlipPending)
    ));
    assert!(rig.journal.take().is_empty(), "the chain is not touched");

    let flipped = rig.flip();

    assert_eq!(flipped.frame.gpu_work, None);
    rig.presenter.when_idle(|| ()).expect("idle");
    rig.presenter
        .set_format(ScanoutDepth::Bits10)
        .expect("a new depth");
    rig.presenter.turn_off().expect("turned off");
    assert_eq!(
        rig.journal.take(),
        [
            TtyEntry::Flip,
            TtyEntry::SetFormat(ScanoutDepth::Bits10),
            TtyEntry::TurnOff
        ]
    );
}

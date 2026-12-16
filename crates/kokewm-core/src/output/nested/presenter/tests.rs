// SPDX-License-Identifier: GPL-3.0-or-later
//! The nested presenter with the recording renderer, a fake host and memfd buffers.

use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Transform};
use tracing::Level;

use super::{COMMIT_TRACE, NestedPresenter};
use crate::backend::nested::HostBufferId;
use crate::backend::nested::window::CommitPlan;
use crate::drm_modifiers::I915_4_TILED_DG2_RC_CCS;
use crate::output::nested::chain::{HOST_BUFFERS, IN_FLIGHT};
use crate::output::{
    FrameId, OutputPresenter, PlaneOutcome, PresentError, PresentOutcome, PresentedFrame,
};
use crate::testkit::fake_host::{FakeHostSurface, HostRequest};
use crate::testkit::log_capture::capture;
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{RecordedOp, RecordingRenderer};

/// The slot count of Smithay's `Swapchain` (`SLOT_CAP`, not exported).
const SLOT_CAP: usize = 4;
const W: i32 = 64;
const H: i32 = 48;
const RED: Color32F = Color32F::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Color32F = Color32F::new(0.0, 0.0, 1.0, 1.0);

type Presenter = NestedPresenter<FakeHostSurface, MemfdAllocator>;

fn output(w: i32, h: i32) -> Output {
    let output = Output::new(
        "nested-test".into(),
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
            size: (w, h).into(),
            refresh: 60_000,
        }),
        Some(Transform::Normal),
        Some(Scale::Integer(1)),
        Some((0, 0).into()),
    );
    output
}

fn xr24(modifier: Modifier) -> Format {
    Format {
        code: Fourcc::Xrgb8888,
        modifier,
    }
}

fn plan(ack: Option<u32>) -> CommitPlan {
    CommitPlan {
        ack,
        viewport_dst: koke_geom::Size::new(W, H).expect("a valid size"),
    }
}

fn buffer_rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, BufferCoords> {
    Rectangle::new((x, y).into(), (w, h).into())
}

/// A solid part whose identity survives across frames.
struct Part {
    id: Id,
    geometry: Rectangle<i32, Physical>,
    commit: CommitCounter,
    color: Color32F,
}

impl Part {
    fn new(x: i32, y: i32, w: i32, h: i32, color: Color32F) -> Self {
        Self {
            id: Id::new(),
            geometry: Rectangle::new((x, y).into(), (w, h).into()),
            commit: CommitCounter::default(),
            color,
        }
    }

    fn recolor(&mut self, color: Color32F) {
        self.color = color;
        self.commit.increment();
    }

    fn element(&self) -> SolidColorRenderElement {
        SolidColorRenderElement::new(
            self.id.clone(),
            self.geometry,
            self.commit,
            self.color,
            Kind::Unspecified,
        )
    }
}

/// A presenter on a 64x48 output with its renderer, host and census.
struct Rig {
    renderer: RecordingRenderer,
    presenter: Presenter,
    census: Census,
    output: Output,
}

impl Rig {
    fn new() -> Self {
        Self::with_format(vec![Modifier::Linear], FakeHostSurface::new(accepted()))
    }

    fn with_format(modifiers: Vec<Modifier>, host: FakeHostSurface) -> Self {
        let output = output(W, H);
        let census = Census::default();
        let presenter = NestedPresenter::new(
            host,
            MemfdAllocator::new(),
            (Fourcc::Xrgb8888, modifiers),
            &output,
            census.clone(),
        );
        Self {
            renderer: RecordingRenderer::new(),
            presenter,
            census,
            output,
        }
    }

    /// Changes the output's mode, as the render state's `reconfigure` does.
    fn set_mode(&mut self, w: i32, h: i32) {
        self.output.change_current_state(
            Some(Mode {
                size: (w, h).into(),
                refresh: 60_000,
            }),
            None,
            None,
            None,
        );
    }

    /// The host releases `id`, and the presenter learns of it.
    fn release(&mut self, id: HostBufferId) {
        self.presenter.host_mut().release(id);
        self.presenter.released(id);
    }

    fn present(
        &mut self,
        parts: &[&Part],
        ack: Option<u32>,
    ) -> Result<PresentOutcome, PresentError> {
        let elements: Vec<_> = parts.iter().map(|p| p.element()).collect();
        self.presenter
            .present(&mut self.renderer, &elements, plan(ack))
    }

    /// Presents and returns the committed buffer and damage.
    fn commit(&mut self, parts: &[&Part]) -> (HostBufferId, Vec<Rectangle<i32, BufferCoords>>) {
        let outcome = self.present(parts, None).expect("a successful present");
        assert!(matches!(outcome, PresentOutcome::Queued(..)), "{outcome:?}");
        match self.requests().last() {
            Some(HostRequest::Commit { id, damage, .. }) => (*id, damage.clone()),
            other => panic!("the last request is not a commit: {other:?}"),
        }
    }

    /// Commits a frame that always has damage: a new element.
    fn commit_changed(&mut self) -> (HostBufferId, Vec<Rectangle<i32, BufferCoords>>) {
        self.commit(&[&Part::new(1, 1, 2, 2, RED)])
    }

    fn requests(&self) -> &[HostRequest] {
        self.presenter.host().requests()
    }

    fn registrations(&self) -> Vec<HostBufferId> {
        self.requests()
            .iter()
            .filter_map(|r| match r {
                HostRequest::Register { id, .. } => Some(*id),
                _ => None,
            })
            .collect()
    }

    /// Asserts that every buffer was unregistered at most once and only while registered.
    fn assert_unregistered_once(&self) {
        let mut seen = std::collections::HashSet::new();
        for r in self.requests() {
            match r {
                HostRequest::Unregister(id) => assert!(seen.insert(*id), "{id:?} twice"),
                HostRequest::UnregisterUnknown(id) => panic!("{id:?} was not registered"),
                _ => {}
            }
        }
    }

    /// Asserts that every recorded frame drew an output of its framebuffer's size.
    fn assert_frames_fill_their_buffers(&self) {
        let binds: Vec<_> = self
            .renderer
            .resource_ops()
            .iter()
            .filter_map(|op| match op {
                RecordedOp::Bind { size, .. } => Some(*size),
                _ => None,
            })
            .collect();
        let frames: Vec<_> = self
            .renderer
            .frames()
            .iter()
            .map(|f| f.output_size)
            .collect();
        assert_eq!(binds.len(), frames.len(), "one bind per frame");
        for (bind, frame) in binds.iter().zip(&frames) {
            assert_eq!(
                (bind.w, bind.h),
                (frame.w, frame.h),
                "bind {binds:?}, frames {frames:?}"
            );
        }
    }
}

fn accepted() -> FormatSet {
    FormatSet::from_iter([xr24(Modifier::Linear)])
}

/// P0 (m5a-plan 4.10): the frames committed to the host are numbered by the presenter, one
/// by one; a present with nothing to draw takes no number.
#[test]
fn the_frames_committed_to_the_host_are_numbered_one_by_one() {
    let mut rig = Rig::new();
    let part = Part::new(4, 4, 8, 8, RED);
    let id = |outcome: Result<PresentOutcome, PresentError>| match outcome {
        Ok(PresentOutcome::Queued(frame, _)) => Some(frame.id),
        Ok(PresentOutcome::Skipped) => None,
        Err(e) => panic!("a present failed: {e}"),
    };

    let first = id(rig.present(&[&part], None));
    let Some(HostRequest::Commit { id: buffer, .. }) = rig.requests().last().cloned() else {
        panic!("a commit: {:?}", rig.requests());
    };
    rig.release(buffer);
    let unchanged = id(rig.present(&[&part], None));
    let second = id(rig.present(&[&Part::new(1, 1, 2, 2, RED)], None));

    assert_eq!(first, Some(FrameId(1)));
    assert_eq!(unchanged, None);
    assert_eq!(second, Some(FrameId(2)));
}

#[test]
fn first_present_full_damage_viewport_and_ack() {
    let mut rig = Rig::new();
    let part = Part::new(4, 4, 8, 8, RED);

    let outcome = rig
        .present(&[&part], Some(5))
        .expect("a successful present");

    assert_eq!(
        outcome,
        PresentOutcome::Queued(
            PresentedFrame {
                id: FrameId(1),
                gpu_work: Some(GpuPoint::new(1)),
            },
            PlaneOutcome::default()
        )
    );
    let [HostRequest::Register { id, modifier }, commit] = rig.requests() else {
        panic!("one registration and one commit: {:?}", rig.requests());
    };
    assert_eq!(*modifier, Modifier::Linear);
    assert_eq!(
        *commit,
        HostRequest::Commit {
            id: *id,
            damage: vec![buffer_rect(0, 0, W, H)],
            plan: plan(Some(5)),
        }
    );
    let frames = rig.renderer.frames();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].output_size, (W, H).into());
    assert!(
        frames[0]
            .ops
            .iter()
            .any(|op| matches!(op, RecordedOp::Solid { color, .. } if *color == RED))
    );
    rig.assert_frames_fill_their_buffers();
}

#[test]
fn second_present_sends_only_damaged_rect() {
    let mut rig = Rig::new();
    let mut part = Part::new(4, 6, 8, 10, RED);
    let background = Part::new(20, 20, 30, 20, BLUE);
    let (first, _) = rig.commit(&[&part, &background]);
    rig.release(first);

    part.recolor(BLUE);
    let (second, damage) = rig.commit(&[&part, &background]);

    assert_eq!(second, first, "the released buffer (age 1) is reused");
    assert_eq!(damage, [buffer_rect(4, 6, 8, 10)]);
}

#[test]
fn no_damage_skips_and_frees_slot() {
    let mut rig = Rig::new();
    let part = Part::new(0, 0, 8, 8, RED);
    let (first, _) = rig.commit(&[&part]);
    rig.release(first);
    let requests = rig.requests().len();

    for _ in 0..8 {
        let outcome = rig.present(&[&part], Some(9)).expect("no error");
        assert_eq!(outcome, PresentOutcome::Skipped);
    }

    assert_eq!(
        rig.requests().len(),
        requests,
        "a skipped frame sends nothing"
    );
    let moved = Part::new(0, 0, 8, 8, BLUE);
    let (again, _) = rig.commit(&[&moved]);
    assert_eq!(again, first, "skipped frames returned their buffer");
    assert_eq!(rig.registrations(), [first]);
}

#[test]
fn exhausted_slots_report_swapchain_exhausted() {
    let mut rig = Rig::new();
    let mut ids = Vec::new();
    for _ in 0..SLOT_CAP {
        ids.push(rig.commit_changed().0);
    }

    let err = rig.present(&[], None).expect_err("every buffer is held");

    assert!(matches!(err, PresentError::SwapchainExhausted), "{err}");
    ids.dedup();
    assert_eq!(ids.len(), SLOT_CAP);
    rig.release(ids[2]);
    assert_eq!(rig.commit_changed().0, ids[2]);
}

#[test]
fn slot_not_reacquired_before_release() {
    let mut rig = Rig::new();
    let (a, _) = rig.commit_changed();
    let (b, _) = rig.commit_changed();
    assert_ne!(a, b, "a buffer the host holds is never drawn into");

    rig.release(a);
    let (c, _) = rig.commit_changed();

    assert_eq!(c, a);
}

#[test]
fn resize_unregisters_old_buffers_only_after_release() {
    let mut rig = Rig::new();
    let (a, _) = rig.commit_changed();
    let (b, _) = rig.commit_changed();
    rig.release(a);

    rig.set_mode(32, 16);
    let (c, damage) = rig.commit_changed();

    let pos = |wanted: &HostRequest| {
        rig.requests()
            .iter()
            .position(|r| r == wanted)
            .unwrap_or_else(|| panic!("{wanted:?} not sent: {:?}", rig.requests()))
    };
    let register_c = rig
        .requests()
        .iter()
        .position(|r| matches!(r, HostRequest::Register { id, .. } if *id == c))
        .expect("the new buffer is registered");
    assert!(
        pos(&HostRequest::Unregister(a)) < register_c,
        "the free old buffer goes first"
    );
    assert!(
        !rig.requests().contains(&HostRequest::Unregister(b)),
        "the held buffer stays until its release"
    );
    assert_eq!(rig.presenter.host().live_buffers(), [b, c]);
    let binds: Vec<_> = rig
        .renderer
        .resource_ops()
        .iter()
        .filter_map(|op| match op {
            RecordedOp::Bind { size, .. } => Some(*size),
            _ => None,
        })
        .collect();
    assert_eq!(binds.last(), Some(&(32, 16).into()));
    assert_eq!(damage, [buffer_rect(0, 0, 32, 16)]);
    rig.assert_frames_fill_their_buffers();

    rig.release(b);
    assert_eq!(rig.requests().last(), Some(&HostRequest::Unregister(b)));
    assert_eq!(rig.presenter.host().live_buffers(), [c]);
    rig.assert_unregistered_once();
}

#[test]
fn unprobed_modifier_never_registered() {
    let mut unprobed = Rig::with_format(
        vec![I915_4_TILED_DG2_RC_CCS],
        FakeHostSurface::new(accepted()),
    );
    let err = unprobed
        .present(&[], Some(1))
        .expect_err("never registered");
    assert!(
        matches!(&err, PresentError::Allocate(e) if e.kind() == std::io::ErrorKind::InvalidData),
        "an unprobed buffer is a failed allocation, not a lost host: {err}"
    );
    assert!(unprobed.requests().is_empty());

    let mut host = FakeHostSurface::new(accepted());
    host.fail_register(Modifier::Linear);
    let mut failed = Rig::with_format(vec![Modifier::Linear], host);
    assert!(failed.present(&[], Some(1)).is_err());
    assert!(failed.present(&[], Some(1)).is_err(), "the slot was freed");
    assert!(failed.requests().is_empty());
    assert_eq!(failed.census.snapshot().count(HOST_BUFFERS), 0);
}

/// m2-plan O4: the host fails a present as `PresentError::Host` only before anything is drawn
/// or submitted (a frame the host does not take after its submission is `Undelivered`, with
/// its point), so such a failure holds no client buffer (`FrameError::hold_point`).
#[test]
fn a_lost_host_fails_a_present_before_anything_is_submitted() {
    let mut rig = Rig::new();
    rig.presenter.host_mut().lose_next_register();

    let err = rig
        .present(&[&Part::new(1, 1, 2, 2, RED)], None)
        .expect_err("the registration fails");

    assert!(matches!(err, PresentError::Host(_)), "{err}");
    assert!(rig.renderer.frames().is_empty(), "nothing was drawn");
    assert!(rig.requests().is_empty());
    let (id, _) = rig.commit_changed();
    assert_eq!(rig.registrations(), [id], "the next present draws");
}

#[test]
fn render_failure_is_a_render_error_and_frees_the_buffer() {
    let mut rig = Rig::new();
    rig.renderer.fail_next_finish();

    let err = rig.present(&[], Some(2)).expect_err("the finish fails");

    assert!(matches!(err, PresentError::Render(_)), "{err}");
    assert!(
        !rig.requests()
            .iter()
            .any(|r| matches!(r, HostRequest::Commit { .. })),
        "a failed frame is never committed"
    );
    let (id, damage) = rig.commit_changed();
    assert_eq!(rig.registrations(), [id], "the buffer was reused");
    assert_eq!(damage, [buffer_rect(0, 0, W, H)]);
}

#[test]
fn drawn_frame_that_never_reaches_the_host_forces_a_full_frame() {
    let mut rig = Rig::new();
    let (a, _) = rig.commit_changed();
    let part = Part::new(30, 20, 8, 8, BLUE);
    rig.presenter.host_mut().fail_next_commit();

    let err = rig.present(&[&part], None).expect_err("the commit fails");
    assert!(
        matches!(err, PresentError::Undelivered { .. }),
        "the submitted frame's point is handed back: {err}"
    );
    rig.release(a);
    let (again, damage) = rig.commit(&[&part]);

    assert_eq!(again, a);
    assert_eq!(
        damage,
        [buffer_rect(0, 0, W, H)],
        "the undelivered frame's damage is not lost"
    );
}

#[test]
fn reset_buffer_ages_forces_a_full_frame() {
    let mut rig = Rig::new();
    let mut part = Part::new(4, 4, 8, 8, RED);
    let (id, _) = rig.commit(&[&part]);
    rig.release(id);

    rig.presenter.reset_buffer_ages();
    part.recolor(BLUE);
    let (again, damage) = rig.commit(&[&part]);

    assert_eq!(again, id);
    assert_eq!(damage, [buffer_rect(0, 0, W, H)]);
}

#[test]
fn commit_without_buffer_carries_the_ack() {
    let mut rig = Rig::new();

    rig.presenter
        .commit_without_buffer(Some(4))
        .expect("the host accepts it");
    rig.presenter
        .commit_without_buffer(None)
        .expect("the host accepts it");

    assert_eq!(
        rig.requests(),
        [
            HostRequest::CommitWithoutBuffer { ack: Some(4) },
            HostRequest::CommitWithoutBuffer { ack: None }
        ]
    );
}

#[test]
fn census_back_to_baseline_after_200_resize_release_churns() {
    let mut rig = Rig::new();
    let (warm, _) = rig.commit_changed();
    rig.release(warm);
    let baseline = rig.census.snapshot();
    assert_eq!(baseline.count(HOST_BUFFERS), 1);

    let sizes = [(W, H), (32, 16), (W, H), (80, 60)];
    let mut held = std::collections::VecDeque::new();
    for i in 0..200 {
        let (w, h) = sizes[i % sizes.len()];
        rig.set_mode(w, h);
        held.push_back(rig.commit_changed().0);
        if held.len() > 2 {
            let id = held.pop_front().expect("a held buffer");
            rig.release(id);
        }
    }
    rig.set_mode(W, H);
    for id in held.drain(..) {
        rig.release(id);
    }
    let (last, _) = rig.commit_changed();
    rig.release(last);

    crate::assert_census_eq!(baseline, rig.census.snapshot());
    assert_eq!(rig.presenter.host().live_buffers(), [last]);
    assert_eq!(rig.census.snapshot().count(IN_FLIGHT), 0);
    rig.assert_unregistered_once();
    rig.assert_frames_fill_their_buffers();
}

/// The host damage lies where the adapter draws the same Physical rectangle
/// (`frame_ops::FrameSpace`, through koke-geom's inverse output transform), for every
/// output transform, although nested outputs are Normal in M1a.
#[test]
fn damage_maps_to_the_buffer_as_the_adapter_draws() {
    use smithay::backend::renderer::damage::OutputDamageTracker;

    use super::BufferSpace;
    use crate::geom_bridge::{rect_from_smithay, size_from_smithay, transform_from_smithay};

    let mode = (12, 8);
    let damage = Rectangle::<i32, Physical>::new((1, 2).into(), (3, 5).into());
    for transform in [
        Transform::Normal,
        Transform::_90,
        Transform::_180,
        Transform::_270,
        Transform::Flipped,
        Transform::Flipped90,
        Transform::Flipped180,
        Transform::Flipped270,
    ] {
        let tracker = OutputDamageTracker::new(mode, 1.0, transform);
        let space = BufferSpace::of(&tracker).expect("a static mode");
        let output = transform.transform_size(mode.into());
        let drawn = transform_from_smithay(transform)
            .inverse_transform_rect_in(
                rect_from_smithay(damage).expect("a valid rectangle"),
                size_from_smithay(output).expect("a valid size"),
            )
            .expect("inside the output");

        let r = space.to_buffer(damage);

        assert_eq!(
            (r.loc.x, r.loc.y, r.size.w, r.size.h),
            (drawn.left(), drawn.top(), drawn.width(), drawn.height()),
            "{transform:?}"
        );
    }
}

#[test]
fn presenter_follows_only_the_output_it_was_built_from() {
    let rig = Rig::new();
    assert!(rig.presenter.follows(&rig.output));
    assert!(
        !rig.presenter.follows(&output(W, H)),
        "another output of the same mode is another handle"
    );
}

/// The e2e reads this line: each frame on its way to the host, with its buffer, its GPU
/// point, and the state of its fences at the commit (memfd buffers are no dma-bufs, so
/// their write fence is `unknown`).
#[test]
fn a_frame_on_its_way_to_the_host_is_traced_with_its_fences() {
    let mut rig = Rig::new();
    let part = Part::new(4, 4, 8, 8, RED);

    let (outcome, log) = capture(|| rig.present(&[&part], None));

    let Ok(PresentOutcome::Queued(
        PresentedFrame {
            gpu_work: Some(point),
            ..
        },
        _,
    )) = outcome
    else {
        panic!("a frame the GPU drew: {outcome:?}");
    };
    let Some(HostRequest::Commit { id, .. }) = rig.requests().last() else {
        panic!("a commit: {:?}", rig.requests());
    };
    let lines = log.lines(COMMIT_TRACE);
    assert_eq!(lines.len(), 1, "{log:?}");
    let line = lines[0];
    assert_eq!(line.level, Level::TRACE);
    assert_eq!(line.field("host_buffer"), Some(id.0.to_string().as_str()));
    assert_eq!(
        line.field("gpu_point"),
        Some(point.get().to_string().as_str())
    );
    assert_eq!(line.field("write_fence_pending"), Some("unknown"));
    assert!(line.field("query_error").is_some(), "{line:?}");
    assert_eq!(
        line.field("point_reached"),
        Some("true"),
        "the recording renderer's fences are signalled"
    );
}

#[test]
fn frames_that_reach_no_host_commit_are_not_traced() {
    let mut rig = Rig::new();
    let part = Part::new(4, 4, 8, 8, RED);
    let (first, _) = rig.commit(&[&part]);
    rig.release(first);

    let (skipped, log) = capture(|| rig.present(&[&part], None));

    assert_eq!(skipped.ok(), Some(PresentOutcome::Skipped));
    assert!(log.lines(COMMIT_TRACE).is_empty(), "{log:?}");
}

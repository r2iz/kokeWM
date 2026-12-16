// SPDX-License-Identifier: GPL-3.0-or-later
//! The offscreen presenter with the recording renderer and memfd buffers.

use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer as _, Fourcc, Modifier};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Id, Kind};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::utils::{Physical, Rectangle, Size, Transform};

use super::OffscreenPresenter;
use crate::output::{FrameId, OutputPresenter, PresentError, PresentOutcome, PresentedFrame};
use crate::testkit::memfd::MemfdAllocator;
use crate::testkit::recording::{RecordedFrame, RecordedOp, RecordingRenderer};

const W: i32 = 64;
const H: i32 = 48;
const RED: Color32F = Color32F::new(1.0, 0.0, 0.0, 1.0);
const BLUE: Color32F = Color32F::new(0.0, 0.0, 1.0, 1.0);

fn output(w: i32, h: i32) -> Output {
    let output = Output::new(
        "HEADLESS-1".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "kokeWM".into(),
            model: "headless".into(),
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

/// A presenter on a 64x48 output with its renderer.
struct Rig {
    renderer: RecordingRenderer,
    presenter: OffscreenPresenter<MemfdAllocator>,
    output: Output,
}

impl Rig {
    fn new() -> Self {
        let output = output(W, H);
        let presenter = OffscreenPresenter::new(
            MemfdAllocator::new(),
            (Fourcc::Xrgb8888, vec![Modifier::Linear]),
            &output,
        );
        Self {
            renderer: RecordingRenderer::new(),
            presenter,
            output,
        }
    }

    /// Presents `parts`, the first on top.
    fn present(&mut self, parts: &[&Part]) -> Result<PresentOutcome, PresentError> {
        let elements: Vec<_> = parts.iter().map(|p| p.element()).collect();
        self.presenter.present(&mut self.renderer, &elements, ())
    }

    /// Presents a frame that must be queued, and returns it.
    fn submit(&mut self, parts: &[&Part]) -> PresentedFrame {
        match self.present(parts) {
            Ok(PresentOutcome::Queued(frame, _)) => frame,
            other => panic!("not queued: {other:?}"),
        }
    }

    /// Presents a frame that must be queued, and flips it.
    fn show(&mut self, parts: &[&Part]) -> PresentedFrame {
        let frame = self.submit(parts);
        assert_eq!(self.presenter.flipped(), Some(frame));
        frame
    }

    fn shown(&self) -> Option<Dmabuf> {
        self.presenter.shown().cloned()
    }

    fn last_frame(&self) -> &RecordedFrame {
        self.renderer.frames().last().expect("a recorded frame")
    }

    fn binds(&self) -> Vec<smithay::utils::Size<i32, smithay::utils::Buffer>> {
        self.renderer
            .resource_ops()
            .iter()
            .filter_map(|op| match op {
                RecordedOp::Bind { size, .. } => Some(*size),
                _ => None,
            })
            .collect()
    }
}

/// The damaged areas a frame drew its solid parts in, in output coordinates.
fn drawn(frame: &RecordedFrame) -> Vec<Rectangle<i32, Physical>> {
    frame
        .ops
        .iter()
        .flat_map(|op| match op {
            RecordedOp::Solid { dst, damage, .. } => damage
                .iter()
                .map(|d| Rectangle::new(dst.loc + d.loc, d.size))
                .collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn the_first_frame_is_drawn_in_full_and_waits_for_its_flip() {
    let mut rig = Rig::new();
    let background = Part::new(0, 0, W, H, BLUE);

    let frame = rig.submit(&[&background]);

    assert_eq!(
        frame,
        PresentedFrame {
            id: FrameId(1),
            gpu_work: Some(GpuPoint::new(1)),
        }
    );
    assert_eq!(rig.last_frame().output_size, Size::from((W, H)));
    assert_eq!(
        drawn(rig.last_frame()),
        [Rectangle::from_size((W, H).into())]
    );
    assert_eq!(rig.binds(), [(W, H).into()]);
    assert!(rig.presenter.flip_pending());
    assert_eq!(rig.shown(), None, "nothing is shown before the flip");
}

#[test]
fn the_flip_shows_the_pending_frame_once() {
    let mut rig = Rig::new();
    let background = Part::new(0, 0, W, H, BLUE);
    let frame = rig.submit(&[&background]);

    assert_eq!(rig.presenter.flipped(), Some(frame));

    assert!(!rig.presenter.flip_pending());
    let shown = rig.shown().expect("the flipped frame is shown");
    assert_eq!((shown.width(), shown.height()), (64, 48));
    assert_eq!(rig.presenter.flipped(), None, "no flip is pending any more");
    assert_eq!(rig.shown(), Some(shown));
}

/// One frame waits for its vblank at most, as on KMS: the clock never renders while a flip
/// is pending, and a present then is refused without drawing.
#[test]
fn a_present_while_a_flip_is_pending_draws_nothing() {
    let mut rig = Rig::new();
    let mut part = Part::new(4, 4, 8, 8, RED);
    rig.submit(&[&part]);
    let frames = rig.renderer.frames().len();

    part.recolor(BLUE);
    let refused = rig.present(&[&part]);

    assert!(
        matches!(refused, Err(PresentError::SwapchainExhausted)),
        "{refused:?}"
    );
    assert_eq!(rig.renderer.frames().len(), frames);
    assert!(rig.presenter.flip_pending());
}

/// The frame on screen stays readable while the next is drawn into another buffer, which
/// replaces it at its flip.
#[test]
fn the_next_frame_is_drawn_into_another_buffer_and_replaces_the_shown_one_at_its_flip() {
    let mut rig = Rig::new();
    let mut part = Part::new(4, 4, 8, 8, RED);
    let background = Part::new(0, 0, W, H, BLUE);
    rig.show(&[&part, &background]);
    let first = rig.shown().expect("shown");

    part.recolor(BLUE);
    rig.submit(&[&part, &background]);
    assert_eq!(rig.shown(), Some(first.clone()), "until the flip");

    rig.presenter.flipped().expect("the flip");
    let second = rig.shown().expect("shown");
    assert_ne!(second, first);
}

/// A buffer drawn before is drawn again at its age: only what changed since its frame.
#[test]
fn a_buffer_drawn_before_gets_only_the_damage_of_its_age() {
    let mut rig = Rig::new();
    let mut part = Part::new(4, 6, 8, 10, RED);
    let background = Part::new(0, 0, W, H, BLUE);
    rig.show(&[&part, &background]);
    rig.show(&[&part, &background]);

    part.recolor(BLUE);
    rig.show(&[&part, &background]);

    let changed = Rectangle::<i32, Physical>::new((4, 6).into(), (8, 10).into());
    let drawn = drawn(rig.last_frame());
    assert!(!drawn.is_empty());
    assert!(
        drawn.iter().all(|d| changed.contains_rect(*d)),
        "only the changed part: {drawn:?}"
    );
}

#[test]
fn an_unchanged_frame_is_skipped_and_queues_nothing() {
    let mut rig = Rig::new();
    let part = Part::new(4, 4, 8, 8, RED);
    rig.show(&[&part]);
    rig.show(&[&part]);
    let shown = rig.shown();

    for _ in 0..8 {
        assert_eq!(
            rig.present(&[&part]).expect("no error"),
            PresentOutcome::Skipped
        );
    }

    assert!(!rig.presenter.flip_pending());
    assert_eq!(rig.shown(), shown);
}

/// After `reset_buffer_ages` (an invalidated render state) the next frame is drawn in full;
/// the frame on screen stays shown and readable until the next flip.
#[test]
fn reset_buffer_ages_draws_the_next_frame_in_full_and_keeps_the_shown_one() {
    let mut rig = Rig::new();
    let part = Part::new(4, 4, 8, 8, RED);
    let background = Part::new(0, 0, W, H, BLUE);
    rig.show(&[&part, &background]);
    rig.show(&[&part, &background]);
    let shown = rig.shown().expect("shown");

    rig.presenter.reset_buffer_ages();
    assert_eq!(rig.shown(), Some(shown.clone()));
    rig.show(&[&part, &background]);

    let drawn = drawn(rig.last_frame());
    assert!(
        drawn.contains(&Rectangle::new((4, 4).into(), (8, 8).into())),
        "the part in full: {drawn:?}"
    );
    let covered: i32 = drawn.iter().map(|d| d.size.w * d.size.h).sum();
    assert_eq!(covered, W * H, "the whole output once: {drawn:?}");
    assert_ne!(rig.shown(), Some(shown));
}

/// The buffers follow the output's mode at each present.
#[test]
fn the_buffers_follow_the_mode_of_the_output() {
    let mut rig = Rig::new();
    let part = Part::new(4, 4, 8, 8, RED);
    rig.show(&[&part]);

    rig.output.change_current_state(
        Some(Mode {
            size: (32, 24).into(),
            refresh: 60_000,
        }),
        None,
        None,
        None,
    );
    rig.show(&[&part]);

    assert_eq!(rig.binds(), [(W, H).into(), (32, 24).into()]);
    let shown = rig.shown().expect("shown");
    assert_eq!((shown.width(), shown.height()), (32, 24));
    assert!(rig.presenter.follows(&rig.output));
}

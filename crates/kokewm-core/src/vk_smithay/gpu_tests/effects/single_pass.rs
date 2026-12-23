// SPDX-License-Identifier: GPL-3.0-or-later
//! The frames that go to their target in a single pass, past the scene, through the render state
//! and the TTY's presenter (ADR-011's `SinglePass`): the frames that read the scene after them
//! show what they should, and none reads what the scene does not hold (koke-render refuses such a
//! frame with `ContractError::OutOfBounds`).

use smithay::backend::renderer::element::solid::SolidColorRenderElement;
use smithay::backend::renderer::element::{Element, Id, RenderElement, render_elements};
use smithay::backend::renderer::utils::CommitCounter;
use smithay::utils::user_data::UserDataMap;
use smithay::utils::{Buffer as BufferCoords, Physical, Rectangle, Scale, Transform};

use super::cursor::{captured_at, host_capture};
use super::{MODE, Part, Rgb, Rig, code, contains, invert, logical, opaque, overlay_solid, phys};
use crate::elements::effect::{BackdropEffect, EffectOps, EffectRenderer};
use crate::elements::scene::{
    OverlayKey, SceneBackdrop, SceneCursor, SceneImage, SceneOverlay, SceneSnapshot,
};
use crate::output::capture::{CaptureImageKey, CaptureView as _, Receipt};
use crate::output::{
    InvalidateReason, OutputPresenter as _, OutputSceneOps as _, OutputViewSource as _, PlaneFlags,
    PresentOutcome,
};

/// The 8-bit code `c` as a component: a single pass writes nothing but codes.
const fn of_code(c: u8) -> f64 {
    c as f64 / 255.0
}

const GROUND: Rgb = [of_code(51), of_code(102), of_code(204)];
/// The square's colors, in turns.
const SQUARES: [Rgb; 2] = [
    [of_code(255), of_code(17), of_code(34)],
    [of_code(0), of_code(136), of_code(85)],
];
/// More frames than the render state keeps in two passes after one that read the scene.
const REST_FRAMES: usize = 16;

fn square() -> Rectangle<i32, Physical> {
    phys(12, 12, 10, 10)
}

/// The backdrop, over a part of the square and of the background.
fn backdrop() -> Rectangle<i32, Physical> {
    phys(8, 8, 9, 20)
}

fn cursor() -> Rectangle<i32, Physical> {
    phys(20, 18, 4, 4)
}

/// An opaque square of the `i`th color over an opaque background of the whole output.
pub(super) fn plain(i: usize) -> SceneSnapshot {
    SceneSnapshot {
        overlays: vec![
            overlay_solid(2, logical(12.0, 12.0, 10.0, 10.0), SQUARES[i % 2]),
            overlay_solid(3, logical(0.0, 0.0, 64.0, 64.0), GROUND),
        ],
        ..SceneSnapshot::default()
    }
}

pub(super) fn plain_at(i: usize) -> impl Fn((i32, i32)) -> Rgb {
    move |at| {
        if contains(square(), at) {
            SQUARES[i % 2]
        } else {
            GROUND
        }
    }
}

/// [`plain`] under an inverting backdrop.
fn inverted(i: usize) -> SceneSnapshot {
    let mut scene = plain(i);
    scene.overlays.insert(
        0,
        SceneOverlay::Backdrop(SceneBackdrop {
            key: OverlayKey(1),
            rect: logical(8.0, 8.0, 9.0, 20.0),
            effect: BackdropEffect::Invert,
        }),
    );
    scene
}

/// [`plain`] under an opaque white cursor, which no plane is offered.
fn pointed(i: usize) -> SceneSnapshot {
    SceneSnapshot {
        cursor: Some(SceneCursor::Image(SceneImage {
            key: OverlayKey(4),
            pixels: vec![255; 4 * 4 * 4].into(),
            size: koke_geom::Size::new(4, 4).expect("a valid size"),
            loc: koke_geom::Point::new(20.0, 18.0),
        })),
        ..plain(i)
    }
}

impl Rig {
    fn is_stale(&self) -> bool {
        self.state.scene().is_stale()
    }

    /// Shows [`plain`] frames, each unlike the one before, until one goes in a single pass:
    /// each shows what it should. How many frames went in two, and the index of the last one.
    fn until_single_pass(&mut self, from: usize) -> (usize, usize) {
        for n in 0..REST_FRAMES {
            let i = from + n;
            let what = format!("plain frame {n} from {from}");
            self.show(&plain(i), &what);
            self.assert_shows_by(plain_at(i), &what);
            // Each frame's GPU work completes before the next is submitted (J-944).
            self.env.settle();
            if self.is_stale() {
                return (n, i);
            }
        }
        panic!("no frame went in a single pass in {REST_FRAMES} frames");
    }
}

/// The frames of an opaque SDR scene go in a single pass once the output is told to, partial ones
/// too, and leave the scene stale. A capture, a backdrop and a cursor in the tile, each right
/// after such a frame and each drawn over a scene that did not change since, draw all of the
/// scene in their own frame and show it exactly; the scene then holds the latest frame. The next
/// frames go in two passes for a while, exact as well, then in a single one again.
#[test]
fn frames_that_read_the_scene_after_a_single_pass_show_it_exactly() {
    let mut rig = Rig::new(
        "frames_that_read_the_scene_after_a_single_pass_show_it_exactly",
        Transform::Normal,
    );
    rig.show(&plain(0), "before it is enabled");
    assert!(!rig.is_stale(), "two passes until it is enabled");
    rig.state.enable_single_pass();

    let (two, last) = rig.until_single_pass(1);
    assert_eq!(two, 0, "nothing read the scene");
    rig.show(&plain(last + 1), "a partial frame");
    rig.assert_shows_by(plain_at(last + 1), "a partial frame");
    assert!(rig.is_stale(), "a partial frame goes in a single pass too");
    rig.env.settle();
    let last = last + 1;

    let captured = rig.capture_showing(plain(last), false, "a capture");
    for at in [(0, 0), (12, 12), (21, 21), (22, 22), (63, 47)] {
        assert_eq!(
            captured_at(&captured, at),
            plain_at(last)(at).map(code),
            "the capture at {at:?}"
        );
    }
    assert!(!rig.is_stale(), "the capture's frame drew the scene");
    rig.assert_shows_by(plain_at(last), "the capture's frame");
    let (two, last) = rig.until_single_pass(last + 1);
    assert!(two > 0, "the single pass rests after the capture");

    rig.show(&inverted(last), "a backdrop");
    let under = plain_at(last);
    rig.assert_shows_by(
        |at| {
            if contains(backdrop(), at) {
                invert(under(at))
            } else {
                under(at)
            }
        },
        "a backdrop",
    );
    assert!(!rig.is_stale(), "the backdrop's frame drew the scene");
    rig.env.settle();
    let (two, last) = rig.until_single_pass(last + 1);
    assert!(two > 0, "the single pass rests after the backdrop");

    rig.show(&pointed(last), "a cursor");
    let under = plain_at(last);
    rig.assert_shows_by(
        |at| {
            if contains(cursor(), at) {
                [1.0; 3]
            } else {
                under(at)
            }
        },
        "a cursor",
    );
    assert!(!rig.is_stale(), "the cursor's frame drew the scene");
    rig.env.settle();
    let (two, _) = rig.until_single_pass(last + 1);
    assert!(two > 0, "the single pass rests after the cursor");
    rig.finish();
}

/// The captures no frame carried are let go of, unanswered, while the scene is stale: an encode of
/// it would fail.
#[test]
fn a_capture_without_a_frame_lets_a_stale_scene_be() {
    let mut rig = Rig::new(
        "a_capture_without_a_frame_lets_a_stale_scene_be",
        Transform::Normal,
    );
    rig.state.enable_single_pass();
    rig.show(&plain(0), "a frame in a single pass");
    assert!(rig.is_stale() && rig.state.scene().is_known());

    let (encode, mut receipt, _pixels) = host_capture(&CaptureImageKey::new(), None, false);
    {
        let (output, _) = rig.state.scene_and_presenter_mut();
        let mut view = rig.vk.view(output);
        view.ride(vec![encode]);
        let rest = view.capture_rest();
        assert!(matches!(rest, Ok(None)), "{rest:?}");
    }
    assert!(matches!(receipt.take(), Receipt::Dropped));
    rig.finish();
}

/// An element that inverts what lies under it as it draws, unknown to Smithay, as a plane does
/// whose user's shader reads the backdrop.
#[derive(Debug)]
struct OwnCapture {
    id: Id,
    at: Rectangle<i32, Physical>,
}

impl Element for OwnCapture {
    fn id(&self) -> &Id {
        &self.id
    }

    fn current_commit(&self) -> CommitCounter {
        CommitCounter::default()
    }

    fn src(&self) -> Rectangle<f64, BufferCoords> {
        Rectangle::from_size((1.0, 1.0).into())
    }

    fn geometry(&self, _scale: Scale<f64>) -> Rectangle<i32, Physical> {
        self.at
    }
}

impl<R: EffectRenderer> RenderElement<R> for OwnCapture {
    fn draw(
        &self,
        frame: &mut R::Frame<'_, '_>,
        _src: Rectangle<f64, BufferCoords>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        _opaque_regions: &[Rectangle<i32, Physical>],
        _cache: Option<&UserDataMap>,
    ) -> Result<(), R::Error> {
        let mut ops = R::effects(frame);
        let backdrop = ops.capture_backdrop(dst, BackdropEffect::Invert)?;
        ops.draw_backdrop(&backdrop, dst, damage)
    }
}

render_elements! {
    ReaderElement<R> where R: EffectRenderer;
    Solid = SolidColorRenderElement,
    Reader = OwnCapture,
}

/// An element that captures the scene in its own draw reads under the opaque one in front of it
/// too, where Smithay has nothing drawn, not in a frame of the whole output either. The frame
/// that repairs a stale scene is taken all the same, and shows what is seen of both exactly.
#[test]
fn a_repair_reads_no_stale_pixel_under_an_opaque_element() {
    let mut rig = Rig::new(
        "a_repair_reads_no_stale_pixel_under_an_opaque_element",
        Transform::Normal,
    );
    rig.state.enable_single_pass();
    rig.show(&plain(0), "a frame in a single pass");
    assert!(rig.is_stale());
    rig.env.settle();
    rig.state
        .invalidate_render_state(InvalidateReason::SinglePass);

    let front = phys(12, 12, 10, 10);
    let outcome = {
        let (output, presenter) = rig.state.scene_and_presenter_mut();
        let mut view = rig.vk.view(output);
        let elements: Vec<ReaderElement<_>> = vec![
            solid(front, SQUARES[0]).into(),
            OwnCapture {
                id: Id::new(),
                at: backdrop(),
            }
            .into(),
            solid(phys(0, 0, MODE.0, MODE.1), GROUND).into(),
        ];
        let outcome = presenter.present(&mut view, &elements, PlaneFlags::COMPOSITE);
        if outcome.is_ok() {
            assert!(presenter.flipped().expect("a flip").is_some());
        }
        outcome
    };

    assert!(
        matches!(outcome, Ok(PresentOutcome::Queued(..))),
        "{outcome:?}"
    );
    assert!(!rig.is_stale(), "the repair drew the scene");
    rig.assert_shows_by(
        |at| {
            if contains(front, at) {
                SQUARES[0]
            } else if contains(backdrop(), at) {
                invert(GROUND)
            } else {
                GROUND
            }
        },
        "the repair",
    );
    rig.finish();
}

fn solid(at: Rectangle<i32, Physical>, color: Rgb) -> SolidColorRenderElement {
    let part = Part::new();
    SolidColorRenderElement::new(
        part.id,
        at,
        part.commit,
        opaque(color),
        smithay::backend::renderer::element::Kind::Unspecified,
    )
}

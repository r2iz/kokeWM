// SPDX-License-Identifier: GPL-3.0-or-later
//! Framebuffer-effect behavior of `BackdropElement` under Smithay's real `OutputDamageTracker`.

use smithay::{
    backend::renderer::{
        Color32F, Frame, Renderer,
        damage::{self, OutputDamageTracker},
        element::{
            Element, Id, Kind, RenderElement, render_elements, solid::SolidColorRenderElement,
        },
        utils::CommitCounter,
    },
    output::{Mode, Output, PhysicalProperties, Subpixel},
    utils::{Physical, Rectangle, Transform, user_data::UserDataMap},
};

use super::{
    backdrop::BackdropElement,
    effect::{BackdropEffect, EffectRenderer},
};
use crate::testkit::recording::{
    RecordedOp, RecordingError, RecordingFramebuffer, RecordingOutputRenderer, RecordingRenderer,
};

const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);
const OPAQUE: Color32F = Color32F::new(0.2, 0.2, 0.2, 1.0);
const TRANSLUCENT: Color32F = Color32F::new(0.0, 0.0, 0.25, 0.5);
/// The effect of the backdrop elements, unless a test says otherwise.
const EFFECT: BackdropEffect = BackdropEffect::Invert;

/// The operations of every recorded frame.
fn recorded_ops(renderer: &RecordingRenderer) -> Vec<Vec<RecordedOp>> {
    renderer
        .frames()
        .iter()
        .map(|frame| frame.ops.clone())
        .collect()
}

fn rect(x: i32, y: i32, w: i32, h: i32) -> Rectangle<i32, Physical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

render_elements! {
    SceneElement<R> where R: EffectRenderer;
    Solid = SolidColorRenderElement,
    Backdrop = BackdropElement,
}

/// A solid-color element whose identity survives across frames.
struct SolidPart {
    id: Id,
    geometry: Rectangle<i32, Physical>,
    commit: CommitCounter,
    color: Color32F,
}

impl SolidPart {
    fn new(geometry: Rectangle<i32, Physical>, color: Color32F) -> Self {
        Self {
            id: Id::new(),
            geometry,
            commit: CommitCounter::default(),
            color,
        }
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

    fn drawn(&self, damage: Vec<Rectangle<i32, Physical>>) -> RecordedOp {
        RecordedOp::Solid {
            dst: self.geometry,
            damage,
            color: self.color,
        }
    }
}

struct BackdropPart {
    id: Id,
    geometry: Rectangle<i32, Physical>,
    commit: CommitCounter,
}

/// Front to back: a translucent element partly over the effect, the effect, a translucent
/// element inside the effect's area, a translucent element away from it, an opaque background.
struct Scene {
    front: SolidPart,
    backdrop: Option<BackdropPart>,
    behind: SolidPart,
    corner: SolidPart,
    background: SolidPart,
}

impl Scene {
    fn new() -> Self {
        Self {
            front: SolidPart::new(rect(50, 50, 20, 20), TRANSLUCENT),
            backdrop: Some(BackdropPart {
                id: Id::new(),
                geometry: effect_area(),
                commit: CommitCounter::default(),
            }),
            behind: SolidPart::new(rect(30, 30, 10, 10), TRANSLUCENT),
            corner: SolidPart::new(rect(80, 80, 10, 10), TRANSLUCENT),
            background: SolidPart::new(rect(0, 0, 100, 100), OPAQUE),
        }
    }

    fn elements<R: EffectRenderer>(&self) -> Vec<SceneElement<R>> {
        let mut elements = vec![SceneElement::from(self.front.element())];
        if let Some(backdrop) = &self.backdrop {
            elements.push(SceneElement::from(BackdropElement::new(
                backdrop.id.clone(),
                backdrop.geometry,
                backdrop.commit,
                EFFECT,
            )));
        }
        elements.extend([
            SceneElement::from(self.behind.element()),
            SceneElement::from(self.corner.element()),
            SceneElement::from(self.background.element()),
        ]);
        elements
    }

    fn backdrop_mut(&mut self) -> &mut BackdropPart {
        self.backdrop.as_mut().expect("the scene has a backdrop")
    }

    /// The operations of a frame that redraws the whole output.
    ///
    /// On such a frame Smithay cuts the effect's area out of every opaque region and keeps only
    /// the first remaining piece, so `clear_at` includes more than the uncovered area.
    fn full_frame(
        &self,
        backdrop: u64,
        clear_at: Vec<Rectangle<i32, Physical>>,
    ) -> Vec<RecordedOp> {
        vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: clear_at,
            },
            self.background.drawn(vec![rect(0, 0, 100, 100)]),
            self.corner.drawn(vec![rect(0, 0, 10, 10)]),
            self.behind.drawn(vec![rect(0, 0, 10, 10)]),
            RecordedOp::CaptureBackdrop {
                effect: EFFECT,
                region: effect_area(),
                backdrop,
            },
            RecordedOp::DrawBackdrop {
                backdrop,
                dst: effect_area(),
                damage: vec![rect(0, 0, 40, 40)],
            },
            self.front.drawn(vec![rect(0, 0, 20, 20)]),
        ]
    }
}

fn effect_area() -> Rectangle<i32, Physical> {
    rect(20, 20, 40, 40)
}

/// A scene rendered through a real damage tracker; frames after the first use buffer age 1.
struct Harness {
    renderer: RecordingRenderer,
    framebuffer: RecordingFramebuffer,
    output: Output,
    tracker: OutputDamageTracker,
    scene: Scene,
    age: usize,
}

impl Harness {
    /// Renders the first frame and forgets its operations.
    fn after_first_frame() -> Self {
        let mut harness = Self::new();
        harness.render();
        harness
    }

    fn new() -> Self {
        let output = Output::new(
            "test".into(),
            PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "kokewm".into(),
                model: "test".into(),
                serial_number: String::new(),
            },
        );
        output.change_current_state(Some(mode(100, 100)), None, None, None);
        Self {
            renderer: RecordingRenderer::new(),
            framebuffer: RecordingFramebuffer::new((120, 100).into()),
            tracker: OutputDamageTracker::from_output(&output),
            output,
            scene: Scene::new(),
            age: 0,
        }
    }

    /// Renders one frame and returns the operations of every frame that was started.
    fn render(&mut self) -> Vec<Vec<RecordedOp>> {
        self.try_render()
            .expect("the recording renderer fails only when told to");
        self.renderer
            .take_frames()
            .into_iter()
            .map(|frame| frame.ops)
            .collect()
    }

    /// Renders one frame, leaving its operations in the renderer's log.
    fn try_render(&mut self) -> Result<(), damage::Error<RecordingError>> {
        let elements = self.scene.elements::<RecordingRenderer>();
        self.tracker.render_output(
            &mut self.renderer,
            &mut self.framebuffer,
            self.age,
            &elements,
            CLEAR,
        )?;
        self.age = 1;
        Ok(())
    }
}

fn mode(w: i32, h: i32) -> Mode {
    Mode {
        size: (w, h).into(),
        refresh: 60_000,
    }
}

#[test]
fn effect_renderer_bound_compiles_for_recording_and_output_renderer() {
    fn render_backdrop<R: EffectRenderer>(renderer: &mut R, framebuffer: &mut R::Framebuffer<'_>) {
        let mut tracker = OutputDamageTracker::new((100, 100), 1.0, Transform::Normal);
        let element =
            BackdropElement::new(Id::new(), effect_area(), CommitCounter::default(), EFFECT);
        tracker
            .render_output(renderer, framebuffer, 0, &[element], CLEAR)
            .expect("the recording renderer does not fail");
    }
    let expected = |backdrop| {
        vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: vec![rect(0, 0, 100, 100)],
            },
            RecordedOp::CaptureBackdrop {
                effect: EFFECT,
                region: effect_area(),
                backdrop,
            },
            RecordedOp::DrawBackdrop {
                backdrop,
                dst: effect_area(),
                damage: vec![rect(0, 0, 40, 40)],
            },
        ]
    };
    let mut renderer = RecordingRenderer::new();
    let mut framebuffer = RecordingFramebuffer::new((100, 100).into());

    render_backdrop(&mut renderer, &mut framebuffer);
    render_backdrop(
        &mut RecordingOutputRenderer::new(&mut renderer),
        &mut framebuffer,
    );

    assert_eq!(recorded_ops(&renderer), [expected(0), expected(1)]);
}

#[test]
fn the_capture_carries_the_elements_effect() {
    for effect in [BackdropEffect::Copy, BackdropEffect::Invert] {
        let mut tracker = OutputDamageTracker::new((100, 100), 1.0, Transform::Normal);
        let element =
            BackdropElement::new(Id::new(), effect_area(), CommitCounter::default(), effect);
        let mut renderer = RecordingRenderer::new();
        let mut framebuffer = RecordingFramebuffer::new((100, 100).into());

        tracker
            .render_output(&mut renderer, &mut framebuffer, 0, &[element], CLEAR)
            .expect("the recording renderer does not fail");

        let ops = recorded_ops(&renderer).concat();
        assert!(
            ops.contains(&RecordedOp::CaptureBackdrop {
                effect,
                region: effect_area(),
                backdrop: 0,
            }),
            "{effect:?}: {ops:?}"
        );
    }
}

#[test]
fn effect_past_the_output_edge_captures_its_whole_geometry_and_draws_clipped_damage() {
    let partly_off = rect(-10, 20, 40, 40);
    let mut tracker = OutputDamageTracker::new((100, 100), 1.0, Transform::Normal);
    let element = BackdropElement::new(Id::new(), partly_off, CommitCounter::default(), EFFECT);
    let mut renderer = RecordingRenderer::new();
    let mut framebuffer = RecordingFramebuffer::new((100, 100).into());

    tracker
        .render_output(&mut renderer, &mut framebuffer, 0, &[element], CLEAR)
        .expect("the recording renderer does not fail");

    assert_eq!(
        recorded_ops(&renderer),
        [vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: vec![rect(0, 0, 100, 100)],
            },
            RecordedOp::CaptureBackdrop {
                effect: EFFECT,
                region: partly_off,
                backdrop: 0,
            },
            RecordedOp::DrawBackdrop {
                backdrop: 0,
                dst: partly_off,
                damage: vec![rect(10, 0, 30, 40)],
            },
        ]]
    );
}

#[test]
fn draw_without_a_captured_backdrop_draws_nothing() {
    let mut renderer = RecordingRenderer::new();
    let mut framebuffer = RecordingFramebuffer::new((100, 100).into());
    let element = BackdropElement::new(Id::new(), effect_area(), CommitCounter::default(), EFFECT);
    let damage = [rect(0, 0, 40, 40)];
    let empty_cache = UserDataMap::new();

    let mut frame = renderer
        .render(&mut framebuffer, (100, 100).into(), Transform::Normal)
        .expect("the recording renderer does not fail");
    for cache in [None, Some(&empty_cache)] {
        RenderElement::<RecordingRenderer>::draw(
            &element,
            &mut frame,
            element.src(),
            effect_area(),
            &damage,
            &[],
            cache,
        )
        .expect("the recording renderer does not fail");
    }
    let sync = frame
        .finish()
        .expect("the recording renderer does not fail");

    assert!(sync.is_reached());

    assert_eq!(recorded_ops(&renderer), [Vec::new()]);
}

#[test]
fn first_frame_captures_before_drawing_the_effect() {
    let mut harness = Harness::new();

    let frames = harness.render();

    assert_eq!(
        frames,
        [harness.scene.full_frame(0, vec![rect(0, 20, 100, 80)])]
    );
}

#[test]
fn unchanged_scene_starts_no_frame() {
    let mut harness = Harness::after_first_frame();

    let frames = harness.render();

    assert!(frames.is_empty(), "{frames:?}");
}

#[test]
fn damage_behind_the_effect_recaptures() {
    let mut harness = Harness::after_first_frame();
    harness.scene.behind.commit.increment();

    let frames = harness.render();

    let scene = &harness.scene;
    assert_eq!(
        frames,
        [vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: Vec::new()
            },
            scene.background.drawn(vec![effect_area()]),
            scene.behind.drawn(vec![rect(0, 0, 10, 10)]),
            RecordedOp::CaptureBackdrop {
                effect: EFFECT,
                region: effect_area(),
                backdrop: 1
            },
            RecordedOp::DrawBackdrop {
                backdrop: 1,
                dst: effect_area(),
                damage: vec![rect(0, 0, 40, 40)]
            },
            scene.front.drawn(vec![rect(0, 0, 10, 10)]),
        ]]
    );
}

#[test]
fn effect_commit_recaptures() {
    let mut harness = Harness::after_first_frame();
    harness.scene.backdrop_mut().commit.increment();

    let frames = harness.render();

    let scene = &harness.scene;
    assert_eq!(
        frames,
        [vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: Vec::new()
            },
            scene.background.drawn(vec![effect_area()]),
            scene.behind.drawn(vec![rect(0, 0, 10, 10)]),
            RecordedOp::CaptureBackdrop {
                effect: EFFECT,
                region: effect_area(),
                backdrop: 1
            },
            RecordedOp::DrawBackdrop {
                backdrop: 1,
                dst: effect_area(),
                damage: vec![rect(0, 0, 40, 40)]
            },
            scene.front.drawn(vec![rect(0, 0, 10, 10)]),
        ]]
    );
}

#[test]
fn effect_move_recaptures_at_the_new_place() {
    let mut harness = Harness::after_first_frame();
    let moved = rect(21, 20, 40, 40);
    harness.scene.backdrop_mut().geometry = moved;

    let frames = harness.render();

    let scene = &harness.scene;
    assert_eq!(
        frames,
        [vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: Vec::new()
            },
            scene.background.drawn(vec![rect(20, 20, 41, 40)]),
            scene.behind.drawn(vec![rect(0, 0, 10, 10)]),
            RecordedOp::CaptureBackdrop {
                effect: EFFECT,
                region: moved,
                backdrop: 1
            },
            RecordedOp::DrawBackdrop {
                backdrop: 1,
                dst: moved,
                damage: vec![rect(0, 0, 40, 40)]
            },
            scene.front.drawn(vec![rect(0, 0, 11, 10)]),
        ]]
    );
}

#[test]
fn damage_only_in_front_redraws_the_previous_backdrop() {
    let mut harness = Harness::after_first_frame();
    harness.scene.front.commit.increment();

    let frames = harness.render();

    let scene = &harness.scene;
    assert_eq!(
        frames,
        [vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: Vec::new()
            },
            scene.background.drawn(vec![rect(50, 50, 20, 20)]),
            RecordedOp::DrawBackdrop {
                backdrop: 0,
                dst: effect_area(),
                damage: vec![rect(30, 30, 10, 10)]
            },
            scene.front.drawn(vec![rect(0, 0, 20, 20)]),
        ]]
    );
}

#[test]
fn damage_away_from_the_effect_neither_captures_nor_draws_it() {
    let mut harness = Harness::after_first_frame();
    harness.scene.corner.commit.increment();

    let frames = harness.render();

    let scene = &harness.scene;
    assert_eq!(
        frames,
        [vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: Vec::new()
            },
            scene.background.drawn(vec![rect(80, 80, 10, 10)]),
            scene.corner.drawn(vec![rect(0, 0, 10, 10)]),
        ]]
    );
}

#[test]
fn removed_effect_drops_its_cached_backdrop() {
    let mut harness = Harness::after_first_frame();
    assert_eq!(harness.renderer.live_backdrops(), 1);
    harness.scene.backdrop = None;

    let frames = harness.render();

    // The elements behind the effect moved up in z-order, which Smithay damages fully.
    let scene = &harness.scene;
    assert_eq!(
        frames,
        [vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: Vec::new()
            },
            scene.background.drawn(vec![rect(0, 0, 100, 100)]),
            scene.corner.drawn(vec![rect(0, 0, 10, 10)]),
            scene.behind.drawn(vec![rect(0, 0, 10, 10)]),
            scene.front.drawn(vec![rect(0, 0, 20, 20)]),
        ]]
    );
    assert_eq!(harness.renderer.live_backdrops(), 0);
}

#[test]
fn output_resize_recaptures() {
    let mut harness = Harness::after_first_frame();
    harness
        .output
        .change_current_state(Some(mode(120, 100)), None, None, None);

    let frames = harness.render();

    assert_eq!(
        frames,
        [harness
            .scene
            .full_frame(1, vec![rect(100, 0, 20, 20), rect(0, 20, 120, 80)])]
    );
    assert_eq!(harness.renderer.live_backdrops(), 1);
}

#[test]
fn output_transform_change_recaptures() {
    let mut harness = Harness::after_first_frame();
    harness
        .output
        .change_current_state(None, Some(Transform::_90), None, None);

    let frames = harness.render();

    assert_eq!(
        frames,
        [harness.scene.full_frame(1, vec![rect(0, 20, 100, 80)])]
    );
}

// The next three tests pin what an app-level "invalidate render state" must do beyond
// `SceneHistory::invalidate`: Smithay rev 928d4a9 keeps the effect cache in
// `OutputDamageTracker::last_state` (src/backend/renderer/damage/mod.rs:185) and only a new
// tracker or a failed frame clears it.

/// Age 0 only widens the repaint to the whole output (damage/mod.rs:742-761); whether to
/// capture is decided before that from new damage alone (damage/mod.rs:689-735).
#[test]
fn buffer_age_zero_redraws_the_cached_backdrop_without_recapturing() {
    let mut harness = Harness::after_first_frame();
    harness.age = 0;

    let frames = harness.render();

    let scene = &harness.scene;
    assert_eq!(
        frames,
        [vec![
            RecordedOp::Clear {
                color: CLEAR,
                at: Vec::new()
            },
            scene.background.drawn(vec![rect(0, 0, 100, 100)]),
            scene.corner.drawn(vec![rect(0, 0, 10, 10)]),
            scene.behind.drawn(vec![rect(0, 0, 10, 10)]),
            RecordedOp::DrawBackdrop {
                backdrop: 0,
                dst: effect_area(),
                damage: vec![rect(0, 0, 40, 40)]
            },
            scene.front.drawn(vec![rect(0, 0, 20, 20)]),
        ]]
    );
    assert_eq!(harness.renderer.live_backdrops(), 1);
}

/// A new tracker starts from an empty `last_state` (damage/mod.rs:279-293), whose missing size
/// forces every effect to recapture (damage/mod.rs:671-686).
#[test]
fn recreated_damage_tracker_recaptures() {
    let mut harness = Harness::after_first_frame();
    harness.tracker = OutputDamageTracker::from_output(&harness.output);
    assert_eq!(harness.renderer.live_backdrops(), 0);

    let frames = harness.render();

    assert_eq!(
        frames,
        [harness.scene.full_frame(1, vec![rect(0, 20, 100, 80)])]
    );
}

/// `DrmCompositor` keeps its tracker private and only replaces it when the output mode source
/// changes (drm/compositor/mod.rs:1059, 2803-2811), so the app invalidates effect caches by giving
/// every effect element a new `Id`: the old id counts as a removed element, whose cache entry is
/// pruned, and the new id as a new effect, which must capture before it is drawn.
#[test]
fn new_effect_id_drops_the_old_backdrop_and_recaptures() {
    for age in [1, 0] {
        let mut harness = Harness::after_first_frame();
        harness.scene.backdrop_mut().id = Id::new();
        harness.age = age;

        let frames = harness.render();

        let [ops] = frames.as_slice() else {
            panic!("age {age}: expected one frame, got {frames:?}");
        };
        let capture = ops.iter().position(|op| {
            matches!(
                op,
                RecordedOp::CaptureBackdrop { backdrop: 1, region, .. } if *region == effect_area()
            )
        });
        let draw = ops
            .iter()
            .position(|op| matches!(op, RecordedOp::DrawBackdrop { backdrop: 1, .. }));
        assert!(
            capture.is_some() && capture < draw,
            "age {age}: capture must precede draw: {ops:?}"
        );
        assert!(
            !ops.iter()
                .any(|op| matches!(op, RecordedOp::DrawBackdrop { backdrop: 0, .. })),
            "age {age}: the stale backdrop must not be drawn: {ops:?}"
        );
        assert_eq!(harness.renderer.live_backdrops(), 1, "age {age}");
    }
}

/// A failed frame resets `last_state`, effect cache included (damage/mod.rs:966-970).
#[test]
fn failed_frame_drops_the_cached_backdrop_and_the_next_frame_recaptures() {
    let mut harness = Harness::after_first_frame();
    harness.scene.front.commit.increment();
    harness.renderer.fail_next_finish();

    let failed = harness.try_render();

    assert!(
        matches!(
            failed,
            Err(damage::Error::Rendering(RecordingError::Injected))
        ),
        "{failed:?}"
    );
    assert_eq!(harness.renderer.live_backdrops(), 0);
    harness.renderer.take_frames();

    let frames = harness.render();

    assert_eq!(
        frames,
        [harness.scene.full_frame(1, vec![rect(0, 20, 100, 80)])]
    );
}

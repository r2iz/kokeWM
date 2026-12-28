// SPDX-License-Identifier: GPL-3.0-or-later
//! The image a mirror shows (ADR-041 decision 2): the scene of its source composed again, in
//! an FP16 scene of its own, upright and in the source's pixels, for the color of the mirror.
//!
//! - The windows' surfaces adapt to the mirror's own target (its tone mapping and gamut), as
//!   they do on the output they are on: an HDR source shows tone-mapped on an SDR mirror, and
//!   the reverse.
//! - Client buffers the source scans out directly, and a cursor on its cursor plane, are in
//!   the scene as in any other: the mirror composites them.
//! - Smithay's damage tracker draws what changed since the scene composed before, and that
//!   change is all the mirror's frame draws of it ([`MirrorImage::shown`]).
//! - What only the source's scanout shows (the capture indicator's badge, the agents'
//!   controls, a pick's cover, the captures the frame carries) is left out.
//! - The source's zoom is shown by the part of the image it magnifies; a fisheye lens is not.

use koke_color::AdaptTarget;
use koke_geom::{Framebuffer, GeomError, OutputFrame, Size, Transform};
use koke_resource::census::{Census, Tracked};
use koke_resource::retire::GpuPoint;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::{Buffer, DamageBag};
use smithay::utils::{Physical, Rectangle};

use super::HidesDesktop;
use crate::app::census_keys::MIRROR_IMAGES;
use crate::app::effects::SceneGlasses as _;
use crate::elements::color::SceneColor;
use crate::elements::mirrored::{SceneMirrored, magnified};
use crate::elements::overlay::{OverlayCache, capture_elements, output_elements_at};
use crate::elements::scene::{CaptureContent, OutputElement, PostWarp, SceneSnapshot};
use crate::geom_bridge::{mode_size_to_smithay, render_scale_to_smithay};
use crate::output::render_state::FrameError;
use crate::output::{OutputViewSource as _, PresentError, PresentRenderer as _};
use crate::vk_smithay::renderer::shared_scenes::SharedScene;
use crate::vk_smithay::texture::VkFramebuffer;
use crate::vk_smithay::view::OutputRenderer;
use crate::vk_smithay::{OutputScene, VkRenderer};

/// The bytes of a pixel of the image: FP16 RGBA, as an output's scene.
const BYTES_PER_PIXEL: u64 = 8;

/// What a source's frame drew, as its mirrors compose it.
#[derive(Debug)]
pub(crate) struct SourceScene {
    /// Without its cursor and its post-processing.
    scene: SceneSnapshot,
    /// Drawn as any element, in front: an output's frame composites its cursor as it encodes
    /// it, which the image has none of.
    cursor: Option<CaptureContent>,
    warp: Option<PostWarp>,
    /// Where the source shows it.
    frame: OutputFrame,
}

impl SourceScene {
    /// `scene` as the output shown in `frame` drew it.
    pub(crate) fn new(mut scene: SceneSnapshot, frame: OutputFrame) -> Self {
        let cursor = match (scene.cursor_decoration.take(), scene.cursor.take()) {
            (Some(picture), plain) => Some(CaptureContent::PolicyCursor { picture, plain }),
            (None, plain) => plain.map(CaptureContent::Cursor),
        };
        let warp = scene.post.take().and_then(|post| post.warp);
        // What only the source's scanout shows, and what its planes and captures were asked.
        scene.indicator = None;
        scene.scanout_panels.clear();
        scene.scanout_overlays.clear();
        scene.scanout_shapes.clear();
        scene.scanout = None;
        scene.encoded_cursor = None;
        scene.joined_cursor = None;
        scene.captures.clear();
        scene.redacted.clear();
        Self {
            scene,
            cursor,
            warp,
            frame,
        }
    }
}

impl HidesDesktop for SourceScene {
    fn hides_desktop(&self) -> bool {
        self.scene.lock.is_some()
    }
}

/// The GPU work of a composition: the submission's point, and the client buffers it samples,
/// which must stay alive until then.
#[derive(Debug)]
pub(crate) struct Composed {
    pub(crate) point: GpuPoint,
    pub(crate) client_buffers: Vec<Buffer>,
}

/// The image of a source of one geometry, for a mirror of one color.
#[derive(Debug)]
pub(crate) struct MirrorImage {
    /// The source's frame, upright: its pixels before its transform.
    frame: OutputFrame,
    /// The source's frame as the latest scene was composed.
    source: OutputFrame,
    target: AdaptTarget,
    scene: OutputScene,
    shared: SharedScene,
    damage: OutputDamageTracker,
    overlays: OverlayCache,
    /// The cursor's own cache: it is drawn apart from the scene's overlays.
    cursor: OverlayCache,
    /// Names the image's element on the mirror.
    id: Id,
    /// What changed in the image, scene by scene.
    changes: DamageBag<i32, Physical>,
    view: Rectangle<f64, Physical>,
    hides_desktop: bool,
    /// The latest scene was not composed whole: the next one is drawn all over.
    torn: bool,
    _tracked: Tracked,
}

impl HidesDesktop for MirrorImage {
    fn hides_desktop(&self) -> bool {
        self.hides_desktop
    }
}

impl MirrorImage {
    /// An image of nothing yet, for a `source` shown in that frame, `frame` if it is upright, and
    /// a mirror whose color asks `target`.
    fn new(
        vk: &mut VkRenderer,
        census: &Census,
        [frame, source]: [OutputFrame; 2],
        target: AdaptTarget,
    ) -> Result<Self, FrameError> {
        let size = frame.mode_size();
        let scene = vk.create_output_scene(size).map_err(render_error)?;
        let shared = vk.share_scene(&scene);
        let pixels = u64::from(size.w().unsigned_abs()) * u64::from(size.h().unsigned_abs());
        Ok(Self {
            frame,
            source,
            target,
            shared,
            scene,
            damage: OutputDamageTracker::new(
                mode_size_to_smithay(size),
                render_scale_to_smithay(frame.scale()),
                smithay::utils::Transform::Normal,
            ),
            overlays: OverlayCache::new(),
            cursor: OverlayCache::new(),
            id: Id::new(),
            changes: DamageBag::default(),
            view: whole(size),
            hides_desktop: false,
            torn: false,
            _tracked: census.track_bytes(MIRROR_IMAGES, pixels * BYTES_PER_PIXEL),
        })
    }

    /// Whether the image is of the color a mirror that asks `target` shows.
    pub(crate) fn is_for(&self, target: AdaptTarget) -> bool {
        self.target == target
    }

    /// The frame its source was shown in then.
    pub(crate) fn source(&self) -> OutputFrame {
        self.source
    }

    /// The image as the mirror's scene carries it.
    pub(crate) fn shown(&self) -> SceneMirrored {
        SceneMirrored {
            id: self.id.clone(),
            key: self.shared.key(),
            view: self.view,
            damage: self.changes.snapshot(),
        }
    }

    /// Composes `source` into `image` with `vk`, for a mirror whose color asks `target`: into
    /// the image kept, drawing what changed, or into a new one (another geometry or color).
    /// Its glasses are blurred if it `blurs`, else only tinted. `None` when nothing changed.
    /// After a failure the image shows what it did, unless there was no memory for a new one:
    /// what it held is then let go.
    pub(crate) fn compose(
        image: &mut Option<Self>,
        vk: &mut VkRenderer,
        census: &Census,
        source: &SourceScene,
        target: AdaptTarget,
        blurs: bool,
    ) -> Result<Option<Composed>, FrameError> {
        let frame = upright(&source.frame).map_err(render_error)?;
        if let Some(kept) =
            (image.as_mut()).filter(|image| image.frame == frame && image.is_for(target))
        {
            return kept.draw(vk, source, blurs);
        }
        let made = Self::new(vk, census, [frame, source.frame], target);
        let mut made = made.inspect_err(|_| *image = None)?;
        let composed = made.draw(vk, source, blurs)?;
        *image = Some(made);
        Ok(composed)
    }

    fn draw(
        &mut self,
        vk: &mut VkRenderer,
        source: &SourceScene,
        blurs: bool,
    ) -> Result<Option<Composed>, FrameError> {
        let scene = &source.scene;
        // Until the scene is known to be composed, the image may hold either one.
        self.hides_desktop &= source.hides_desktop();
        // No glass of the source is kept here: what its frames marked stale goes.
        self.scene.retain_stale(&|_| false);
        let color = SceneColor {
            surfaces: scene.surface_colors.clone(),
            target: self.target,
            ..SceneColor::default()
        };
        let torn = std::mem::replace(&mut self.torn, true);
        let age = usize::from(self.scene.is_known() && !torn);
        let mut view = vk.view(&mut self.scene);
        let mut elements: Vec<OutputElement<OutputRenderer<'_>>> = Vec::new();
        if let Some(cursor) = &source.cursor {
            let placed = capture_elements(&mut view, cursor, &self.frame, &mut self.cursor, &color)
                .map_err(render_error)?;
            elements.extend(placed.elements);
        }
        let placed = output_elements_at(
            &mut view,
            scene,
            &self.frame,
            &mut self.overlays,
            self.target,
        )
        .map_err(render_error)?;
        elements.extend(placed.elements);
        if !blurs {
            elements.retain(|element| !element.is_glass());
        }
        let client_buffers: Vec<Buffer> = elements
            .iter()
            .flat_map(OutputElement::client_buffers)
            .cloned()
            .collect();
        let rendered = self.damage.render_output(
            &mut view,
            &mut VkFramebuffer::offscreen(self.frame.mode_size()),
            age,
            &elements,
            Color32F::BLACK,
        );
        match rendered {
            Ok(result) => {
                let composed = match result.damage {
                    None => None,
                    Some(damage) => {
                        self.changes.add(damage.iter().copied());
                        let Some(point) = OutputRenderer::completion_point(&result.sync) else {
                            return Err(FrameError {
                                error: PresentError::NonExportableRenderFence,
                                client_buffers,
                            });
                        };
                        Some(Composed {
                            point,
                            client_buffers,
                        })
                    }
                };
                self.torn = false;
                self.source = source.frame;
                self.hides_desktop = source.hides_desktop();
                self.show(zoomed(&self.frame, source.warp));
                Ok(composed)
            }
            Err(e) => Err(FrameError {
                error: PresentError::Render(Box::new(e)),
                client_buffers,
            }),
        }
    }

    /// Shows `view` of the image from now on: new contents all over if it differs.
    fn show(&mut self, view: Rectangle<f64, Physical>) {
        if self.view != view {
            self.view = view;
            self.changes.reset();
        }
    }
}

fn render_error(e: impl std::error::Error + Send + Sync + 'static) -> FrameError {
    FrameError {
        error: PresentError::Render(Box::new(e)),
        client_buffers: Vec::new(),
    }
}

/// All of an image of `size`.
fn whole(size: Size<i32, Framebuffer>) -> Rectangle<f64, Physical> {
    Rectangle::from_size((f64::from(size.w()), f64::from(size.h())).into())
}

/// `frame` without its transform: the same place at the same scale, drawn upright.
fn upright(frame: &OutputFrame) -> Result<OutputFrame, GeomError> {
    let size = frame.physical_size();
    OutputFrame::new(
        frame.origin(),
        Size::new(size.w(), size.h())?,
        frame.scale(),
        Transform::Normal,
    )
}

/// The part of the image of `frame` (upright) that its source shows through `warp`: what a
/// zoom magnifies, all of it otherwise.
fn zoomed(frame: &OutputFrame, warp: Option<PostWarp>) -> Rectangle<f64, Physical> {
    let size = frame.mode_size();
    match warp {
        Some(PostWarp::Zoom { center, factor, .. }) => {
            let k = frame.scale().as_f64();
            let origin = frame.origin().to_f64();
            magnified(
                (size.w(), size.h()).into(),
                ((center.x() - origin.x()) * k, (center.y() - origin.y()) * k).into(),
                factor,
            )
        }
        Some(PostWarp::Fisheye { .. }) | None => whole(size),
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{OutputFrame, Point, Scale120, Size, Transform};

    use smithay::backend::renderer::element::Id;
    use smithay::backend::renderer::utils::CommitCounter;
    use smithay::utils::Rectangle;

    use super::{SourceScene, upright, zoomed};
    use crate::elements::scanout::ScanoutShapeElement;
    use crate::elements::scene::{PostWarp, SceneSnapshot};

    fn frame(transform: Transform) -> OutputFrame {
        OutputFrame::new(
            Point::new(100, 50),
            Size::new(1920, 1080).expect("a size"),
            Scale120::from_wire(180).expect("a scale"),
            transform,
        )
        .expect("a frame")
    }

    #[test]
    fn the_image_is_upright_whatever_the_sources_transform() {
        let turned = upright(&frame(Transform::_90)).expect("a frame");
        assert_eq!(turned.mode_size(), Size::new(1080, 1920).expect("a size"));
        assert_eq!(turned.transform(), Transform::Normal);
        assert_eq!(
            turned.logical_rect(),
            frame(Transform::_90).logical_rect(),
            "the same place on the desktop"
        );
        let plain = frame(Transform::Normal);
        assert_eq!(upright(&plain).expect("a frame"), plain);
    }

    /// An overlay of the policy's, say (ADR-047).
    #[test]
    fn what_the_sources_scanout_alone_shows_is_not_mirrored() {
        let at = Rectangle::new((0, 0).into(), (8, 8).into());
        let picture =
            ScanoutShapeElement::picture(Id::new(), CommitCounter::default(), (), at, 1.0);
        let scene = SceneSnapshot {
            scanout_overlays: vec![picture],
            ..SceneSnapshot::default()
        };
        let mirrored = SourceScene::new(scene, frame(Transform::Normal));
        assert!(mirrored.scene.scanout_overlays.is_empty());
    }

    #[test]
    fn a_zoom_shows_what_it_magnifies_and_a_lens_all() {
        let frame = frame(Transform::Normal);
        let zoom = PostWarp::Zoom {
            center: Point::new(100.0, 50.0),
            factor: 2.0,
            nearest: false,
        };
        let part = zoomed(&frame, Some(zoom));
        assert_eq!((part.loc.x, part.loc.y), (0.0, 0.0), "the output's corner");
        assert_eq!((part.size.w, part.size.h), (960.0, 540.0));
        let lens = PostWarp::Fisheye {
            center: Point::new(500.0, 500.0),
            radius: 100.0,
            zoom: 3.0,
        };
        assert_eq!(zoomed(&frame, Some(lens)), zoomed(&frame, None));
    }
}

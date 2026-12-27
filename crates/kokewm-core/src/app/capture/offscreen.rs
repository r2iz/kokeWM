// SPDX-License-Identifier: GPL-3.0-or-later
//! The captures drawn on offscreens of their own (ADR-010 decision 5): a window's, at the
//! scale its session started at (black in place of one withheld), and the cursor's own image
//! (a cursor session's). The app
//! asks for a frame of one ([`OffscreenCapture`], from `State::offscreen_captures`); the
//! runtime keeps the offscreens and draws those frames ([`Offscreens`]).
//!
//! - A window's capture is encoded from the window's raw layer (ADR-010's M4 addendum;
//!   `app::window_layers`): an image of the renderer's pool that shows the window's surfaces
//!   whatever any output shows, drawn again whole when they changed, and that effects share.
//!   A share of the window's frame (judgment-log 144.3) dressed in the share's pieces is
//!   encoded from the share's decorated layer instead (the surfaces and those pieces in one
//!   image, under a key of its own); undressed (and when the pool refuses that layer an
//!   image), from the raw layer; either way cropped at the frame's corner, which may lie
//!   past the layer (koke-render writes transparent there). The capture keeps only the
//!   history of what changed in it (told to its frames), the layer's changes moved into the
//!   capture's space (the capture's corner at its origin); a switch between the two layers is
//!   all of it.
//! - The cursor's own image is a scene of its own, drawn with Smithay's damage tracker as an
//!   output's is (only what changed in it is drawn again), whose frames encode into their
//!   captures only; when nothing changed, its captures are encoded from it as it is
//!   (decision 3).
//! - The black in place of a withheld window is such a scene too, with nothing in it: a
//!   capture that turns to it or back to its window changes offscreens, so that its next frame
//!   is drawn whole, and its buffers keep nothing of what they showed.
//!
//! An offscreen lives while its session keeps its key, and at most until the device is lost:
//! the runtime drops them all then (ADR-021), and the next frame draws a new one whole.

use std::rc::{Rc, Weak};

use koke_geom::{Framebuffer, OutputFrame, Point, Rect, Scale120, Size, Transform};
use koke_render::EncodeDamage;
use koke_resource::census::{Census, Tracked};
use koke_resource::retire::GpuPoint;
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::damage::OutputDamageTracker;
use smithay::backend::renderer::utils::Buffer;
use smithay::desktop::Window;
use smithay::utils::{IsAlive as _, Physical, Point as SmithayPoint, Rectangle};

use crate::app::census_keys::CAPTURE_OFFSCREENS;
use crate::app::color::planned_colors;
use crate::app::ui::paint::captures::Undressed;
use crate::app::ui::paint::cards::CardPieces;
use crate::app::window_layers::decorated::LayerFailed;
use crate::app::window_layers::{LayerChange, WindowLayers};
use crate::capture::CaptureHistory;
use crate::elements::effect::Radii;
use crate::elements::layer::layer_geometry;
use crate::elements::overlay::{OverlayCache, capture_elements};
use crate::elements::scene::{CaptureContent, OutputElement};
use crate::geom_bridge::{mode_size_to_smithay, render_scale_to_smithay};
use crate::output::capture::{CaptureEncode, CaptureView as _};
use crate::output::render_state::FrameError;
use crate::output::{OutputViewSource as _, PresentError, PresentRenderer as _};
use crate::vk_smithay::layer_store::LayerRevision;
use crate::vk_smithay::texture::{VkFramebuffer, VkTexture};
use crate::vk_smithay::view::OutputRenderer;
use crate::vk_smithay::{OutputScene, VkRenderer, VkSmithayError};
use crate::wm::WindowId;

/// The bytes of a pixel of an offscreen: FP16 RGBA, as an output's scene.
const BYTES_PER_PIXEL: u64 = 8;

/// The GPU work of an offscreen's draw (it shows on no output): the submission's point,
/// and the client buffers it samples, which must stay alive until then.
#[derive(Debug)]
pub(crate) struct OffscreenWork {
    pub(crate) point: GpuPoint,
    pub(crate) client_buffers: Vec<Buffer>,
}

impl OffscreenWork {
    /// Captures encoded from an offscreen as it is: they sample no client buffer.
    pub(super) fn captures(point: GpuPoint) -> Self {
        Self {
            point,
            client_buffers: Vec::new(),
        }
    }
}

/// What keeps a session's offscreen: it lives while a clone of its key does.
#[derive(Clone, Debug, Default)]
pub(crate) struct OffscreenKey(Rc<()>);

impl OffscreenKey {
    /// The key of an offscreen not made yet.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn downgrade(&self) -> Weak<()> {
        Rc::downgrade(&self.0)
    }
}

/// A frame of a capture's offscreen to draw: the offscreen of `key`, of `size` at `scale`,
/// showing `content` (a window's with its `frame`, if it shows one), encoded into `captures`.
#[derive(Debug)]
pub(crate) struct OffscreenCapture {
    pub(crate) key: OffscreenKey,
    pub(crate) size: Size<i32, Framebuffer>,
    pub(crate) scale: Scale120,
    pub(crate) content: CaptureContent,
    pub(crate) frame: Option<CaptureFrame>,
    pub(crate) captures: Vec<CaptureEncode>,
}

impl OffscreenCapture {
    /// The same frames, of a window its captures are not shown.
    pub(crate) fn withheld(self) -> Self {
        Self {
            content: CaptureContent::Withheld,
            frame: None,
            ..self
        }
    }
}

/// A share of a window's frame (judgment-log 144.3): the window, and where the buffer lies from
/// its geometry's corner as the capture snaps it (physical pixels; `app::capture::area`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CaptureFrame {
    pub(crate) window: WindowId,
    pub(crate) pixels: Rect<i32, Framebuffer>,
}

/// Which of a window's layers a window capture's frame was encoded from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dressing {
    /// The raw layer: the window's surfaces.
    Raw,
    /// The rounded client in a frame share whose decoration cannot be drawn.
    RoundedClient,
    /// The rectangular client and its popups when a rounded share cannot be drawn.
    ClippedClient,
    /// The share's decorated layer: the surfaces and the share's pieces.
    Decorated,
}

/// The captures' offscreens, keyed by their sessions' keys without keeping them alive, and
/// the windows whose shares of their frames were told to show them without their decoration.
#[derive(Debug)]
pub(crate) struct Offscreens {
    entries: Vec<Entry>,
    census: Census,
    undressed: Undressings,
}

/// The shares of windows' frames told (DEBUG) to show their windows without their decoration:
/// each window at each scale once for each reason, until a share of it at that scale is dressed
/// again, no share of its frame at that scale lives (the last ended, or the window is shared
/// without its frame), or the window goes (judgment-log 144.3, 144.7).
#[derive(Debug, Default)]
struct Undressings(Vec<Undressing>);

/// A window whose share of its frame at `scale` shows it without its decoration for `why`.
#[derive(Debug)]
struct Undressing {
    window: Window,
    id: WindowId,
    scale: Scale120,
    why: Undressed,
}

#[derive(Debug)]
struct Entry {
    key: Weak<()>,
    /// Its geometry: its size and scale, its corner at the global origin.
    frame: OutputFrame,
    kind: EntryKind,
    _tracked: Tracked,
}

/// The scene of the cursor's own image, or of the black in place of a withheld window.
#[derive(Debug)]
struct SceneOffscreen {
    scene: OutputScene,
    damage: OutputDamageTracker,
    /// The textures of the cursor's images it shows.
    overlays: OverlayCache,
}

#[derive(Debug)]
enum EntryKind {
    /// The cursor's own image, or a withheld window's black: a scene of its own.
    Scene(Box<SceneOffscreen>),
    /// A window's: encoded from the window's raw layer.
    Layer {
        /// What changed in the capture's frames, for their captures.
        changes: CaptureHistory,
        /// What its frames showed last: which layer, its revision and where the capture's
        /// corner lay in it; `None`: nothing yet.
        seen: Option<(Dressing, LayerRevision, SmithayPoint<i32, Physical>)>,
    },
}

impl Offscreens {
    /// No offscreen yet; each is counted in `census` (`capture.offscreens`).
    pub(crate) fn new(census: &Census) -> Self {
        Self {
            entries: Vec::new(),
            census: census.clone(),
            undressed: Undressings::default(),
        }
    }

    /// Drops the offscreens whose sessions are gone, and forgets the windows that went.
    pub(crate) fn sweep(&mut self) {
        self.entries.retain(|e| e.key.strong_count() > 0);
        self.undressed.sweep(None);
    }

    /// The shares of windows' frames live now (`State::frame_shares`, each a window at a
    /// scale): what was told of the others is forgotten.
    pub(crate) fn follow_frame_shares(&mut self, live: &[(WindowId, Scale120)]) {
        self.undressed.sweep(Some(live));
    }

    /// Drops every offscreen (the device is lost: they are of the old one).
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    /// Draws `job` with `vk`. A window's: its captures encoded from the window's raw layer
    /// of `layers` (drawn again first, in the same submission, if the window changed); for a
    /// share of its frame (`job.frame`) dressed in the share's pieces (`dressing`: Ok), from
    /// its share's decorated layer instead (judgment-log 144.3; one whose image the renderer
    /// refuses, past the pool's budget or the device's extent, or that does not fit the
    /// coordinates leaves the share undressed: 144.7), the crop at the frame's corner either way. The cursor's
    /// image: what changed in its offscreen (all of it, for a new one), its captures encoded
    /// in the same submission; or, when nothing changed, its captures encoded from the
    /// offscreen as it is. The client buffers a layer's draw reads are the renderer's to hold
    /// until a submission records it (`VkRenderer::take_submitted_inputs`). A window's share
    /// that shows it undressed is told once (DEBUG) for each scale and reason
    /// ([`Self::follow_frame_shares`]). `None` when nothing was submitted.
    pub(crate) fn draw(
        &mut self,
        vk: &mut VkRenderer,
        layers: &mut WindowLayers,
        job: OffscreenCapture,
        dressing: Option<Result<CardPieces<VkTexture>, Undressed>>,
        fallback_radii: Radii,
    ) -> Result<Option<OffscreenWork>, FrameError> {
        let index = self.entry(vk, &job.key, job.size, job.scale, &job.content)?;
        let Self {
            entries, undressed, ..
        } = self;
        let Entry { frame, kind, .. } = &mut entries[index];
        match (kind, &job.content) {
            (EntryKind::Layer { changes, seen }, CaptureContent::Window(window)) => {
                let crop = job
                    .frame
                    .map_or_else(|| Rect::from_size(job.size), |f| f.pixels);
                let (mut shared, mut why) = (None, None);
                match &dressing {
                    Some(Ok(pieces)) => {
                        let drawn =
                            layers.share_layer(vk, window, pieces.layer_decoration(), job.scale);
                        match share_outcome(drawn).map_err(render_error)? {
                            Ok(layer) => shared = Some(layer),
                            Err(reason) => why = Some(reason),
                        }
                    }
                    Some(Err(reason)) => why = Some(*reason),
                    None => {}
                }
                if let Some(frame) = &job.frame {
                    undressed.tell(window, frame.window, job.scale, why);
                }
                let shown = if let Some(layer) = shared {
                    Some((Dressing::Decorated, layer))
                } else if fallback_radii != Radii::SQUARE {
                    share_outcome(layers.share_client_layer(vk, window, fallback_radii, job.scale))
                        .map_err(render_error)?
                        .ok()
                        .map(|layer| (Dressing::RoundedClient, layer))
                } else {
                    None
                };
                let (dressing, layer) = match shown {
                    Some(layer) => layer,
                    None if fallback_radii != Radii::SQUARE => {
                        let geometry = layer_geometry(window.geometry(), job.scale);
                        let Some((corner, _)) = capture_corner(geometry.loc, crop, geometry.loc)
                        else {
                            return Ok(None);
                        };
                        let capture = Rectangle::new(corner, (job.size.w(), job.size.h()).into());
                        let drawn = layers.clipped_share_layer(vk, window, job.scale, capture);
                        match share_outcome(drawn).map_err(render_error)? {
                            Ok(layer) => (Dressing::ClippedClient, layer),
                            Err(_) => return Ok(None),
                        }
                    }
                    None => match layers.layer(vk, window, job.scale).map_err(render_error)? {
                        Some(layer) => (Dressing::Raw, layer),
                        None => return Ok(None),
                    },
                };
                let Some((corner, from)) = capture_corner(layer.geometry.loc, crop, layer.rect.loc)
                else {
                    return Ok(None);
                };
                follow_layer(
                    changes,
                    seen,
                    dressing,
                    layer.revision,
                    &layer.change,
                    Rectangle::new(corner, (job.size.w(), job.size.h()).into()),
                    job.size,
                );
                let point = vk
                    .capture_layer(&layer.image, from, job.size, changes, job.captures)
                    .map_err(render_error)?;
                Ok(point.map(OffscreenWork::captures))
            }
            (EntryKind::Scene(offscreen), content) => {
                let SceneOffscreen {
                    scene,
                    damage,
                    overlays,
                } = &mut **offscreen;
                draw_scene(
                    vk,
                    frame,
                    scene,
                    damage,
                    overlays,
                    content,
                    job.captures,
                    job.size,
                )
            }
            (
                EntryKind::Layer { .. },
                CaptureContent::Withheld
                | CaptureContent::Cursor(_)
                | CaptureContent::PolicyCursor { .. },
            ) => {
                unreachable!("`entry` keeps an entry only for the kind of content it was made for")
            }
        }
    }

    /// The index of the offscreen of `key` of `size` at `scale` for `content`: the one kept,
    /// or a new one of `vk`'s, which replaces one of another size, scale or kind of content.
    fn entry(
        &mut self,
        vk: &mut VkRenderer,
        key: &OffscreenKey,
        size: Size<i32, Framebuffer>,
        scale: Scale120,
        content: &CaptureContent,
    ) -> Result<usize, FrameError> {
        let weak = key.downgrade();
        let is_window = matches!(content, CaptureContent::Window(_));
        if let Some(index) = self.entries.iter().position(|e| {
            e.key.ptr_eq(&weak)
                && e.frame.mode_size() == size
                && e.frame.scale() == scale
                && matches!(e.kind, EntryKind::Layer { .. }) == is_window
        }) {
            return Ok(index);
        }
        self.entries.retain(|e| !e.key.ptr_eq(&weak));
        let frame = OutputFrame::new(Point::new(0, 0), size, scale, Transform::Normal)
            .map_err(render_error)?;
        let (kind, bytes) = match content {
            // Its pixels are the window's layer's (`gpu.image.layer`).
            CaptureContent::Window(_) => (
                EntryKind::Layer {
                    changes: CaptureHistory::new(),
                    seen: None,
                },
                0,
            ),
            CaptureContent::Withheld
            | CaptureContent::Cursor(_)
            | CaptureContent::PolicyCursor { .. } => {
                let scene = vk.create_output_scene(size).map_err(render_error)?;
                let pixels =
                    u64::from(size.w().unsigned_abs()) * u64::from(size.h().unsigned_abs());
                let kind = EntryKind::Scene(Box::new(SceneOffscreen {
                    scene,
                    damage: OutputDamageTracker::new(
                        mode_size_to_smithay(size),
                        render_scale_to_smithay(scale),
                        smithay::utils::Transform::Normal,
                    ),
                    overlays: OverlayCache::new(),
                }));
                (kind, pixels * BYTES_PER_PIXEL)
            }
        };
        self.entries.push(Entry {
            key: weak,
            frame,
            kind,
            _tracked: self.census.track_bytes(CAPTURE_OFFSCREENS, bytes),
        });
        Ok(self.entries.len() - 1)
    }
}

/// Where a window capture's corner lies (the geometry's, or the frame's band left of and above
/// it: `crop`'s corner from the geometry's at `geometry`) in its layer's tree space, and in the
/// layer's image (whose pixel (0, 0) is the tree's point `rect`); `None` if either does not fit
/// the coordinates (a client places its geometry anywhere: judgment-log 145's C8-1 rule).
fn capture_corner(
    geometry: SmithayPoint<i32, Physical>,
    crop: Rect<i32, Framebuffer>,
    rect: SmithayPoint<i32, Physical>,
) -> Option<(SmithayPoint<i32, Physical>, Point<i32, Framebuffer>)> {
    let at = |geometry: i32, crop: i32, rect: i32| {
        let corner = i64::from(geometry) + i64::from(crop);
        Some((
            i32::try_from(corner).ok()?,
            i32::try_from(corner - i64::from(rect)).ok()?,
        ))
    };
    let (x, from_x) = at(geometry.x, crop.left(), rect.x)?;
    let (y, from_y) = at(geometry.y, crop.top(), rect.y)?;
    Some(((x, y).into(), Point::new(from_x, from_y)))
}

/// Follows a window's layer (which one: `dressing`; at revision `now`, its latest `change`,
/// the capture's rectangle `geometry` in it: the window's geometry, or its frame) for a
/// window's capture of `size`: when it shows another layer or revision than `seen`, or the
/// rectangle moved in it, what changed goes to the capture's `changes`: the layer's change
/// moved into the capture's space (the rectangle's corner at its origin) and clipped to it,
/// if the capture saw the same layer's contents just before at the same place; otherwise all
/// of it (a geometry set without a new buffer moves the picture whole while the revision
/// stays; a raw and a decorated layer's counts are their own).
fn follow_layer(
    changes: &mut CaptureHistory,
    seen: &mut Option<(Dressing, LayerRevision, SmithayPoint<i32, Physical>)>,
    dressing: Dressing,
    now: LayerRevision,
    change: &LayerChange,
    geometry: Rectangle<i32, Physical>,
    size: Size<i32, Framebuffer>,
) {
    let at = geometry.loc;
    if *seen == Some((dressing, now, at)) {
        return;
    }
    let consecutive = seen.is_some_and(|(was, before, was_at)| {
        was == dressing
            && was_at == at
            && LayerRevision {
                content: change.from,
                ..now
            } == before
    });
    let damage = match (&change.area, consecutive) {
        (Some(area), true) => {
            let full = Rect::from_size(size);
            let corner = geometry.loc;
            // In i64, clipped to the capture before it is an i32 again: a corner near the end
            // of the coordinates neither overflows nor loses what lies inside the capture.
            let edge = |at: i32, from: i32, len: i32, size: i32| {
                let near = i64::from(at) - i64::from(from);
                let (low, high) = (near.max(0), (near + i64::from(len)).min(i64::from(size)));
                Some((i32::try_from(low).ok()?, i32::try_from(high).ok()?))
                    .filter(|(low, high)| low < high)
            };
            EncodeDamage::Partial(
                area.iter()
                    .filter_map(|r| {
                        let (left, right) = edge(r.loc.x, corner.x, r.size.w, size.w())?;
                        let (top, bottom) = edge(r.loc.y, corner.y, r.size.h, size.h())?;
                        Rect::from_edges(left, top, right, bottom).ok()
                    })
                    .filter_map(|r| r.intersection(&full))
                    .filter(|r| !r.is_empty())
                    .collect(),
            )
        }
        _ => EncodeDamage::Full,
    };
    changes.push(damage);
    *seen = Some((dressing, now, at));
}

/// Draws the cursor's image `content`, or a withheld window's black, on its offscreen `scene`
/// (with its `damage` tracker and `overlays`), of `out`: what changed in it (all of it, for a
/// new one), `captures` encoded in the same submission; or, when nothing changed, `captures`
/// encoded from the offscreen as it is. A cursor surface is drawn in its color as an SDR
/// output shows it (the cursor's captures are SDR content, encoded with the clip).
#[expect(
    clippy::too_many_arguments,
    reason = "the parts of one offscreen and its job"
)]
fn draw_scene(
    vk: &mut VkRenderer,
    out: &OutputFrame,
    scene: &mut OutputScene,
    damage: &mut OutputDamageTracker,
    overlays: &mut OverlayCache,
    content: &CaptureContent,
    captures: Vec<CaptureEncode>,
    size: Size<i32, Framebuffer>,
) -> Result<Option<OffscreenWork>, FrameError> {
    let age = usize::from(scene.is_known());
    let mut view = vk.view(scene);
    let placed = capture_elements(&mut view, content, out, overlays, &planned_colors())
        .map_err(render_error)?;
    if let Some(first) = placed.unplaced.first() {
        tracing::debug!(error = %first, "a part of a capture's offscreen is left out");
    }
    let elements = placed.elements;
    let client_buffers: Vec<Buffer> = elements
        .iter()
        .flat_map(OutputElement::client_buffers)
        .cloned()
        .collect();
    view.ride(captures);
    let ground = match content {
        CaptureContent::Withheld => Color32F::BLACK,
        CaptureContent::Window(_)
        | CaptureContent::Cursor(_)
        | CaptureContent::PolicyCursor { .. } => Color32F::TRANSPARENT,
    };
    let mut framebuffer = VkFramebuffer::offscreen(size);
    let rendered = damage.render_output(&mut view, &mut framebuffer, age, &elements, ground);
    // The captures no frame carried: from the offscreen as it is.
    let rest = view.capture_rest();
    match rendered {
        Ok(result) if result.damage.is_some() => {
            let point = OutputRenderer::completion_point(&result.sync).ok_or(FrameError {
                error: PresentError::NonExportableRenderFence,
                client_buffers: Vec::new(),
            })?;
            Ok(Some(OffscreenWork {
                point,
                client_buffers,
            }))
        }
        Ok(_) => match rest {
            Ok(point) => Ok(point.map(OffscreenWork::captures)),
            Err(e) => Err(render_error(e)),
        },
        Err(e) => Err(FrameError {
            error: PresentError::Render(Box::new(e)),
            client_buffers,
        }),
    }
}

/// What a share's decorated layer (`drawn`: `WindowLayers::share_layer`'s answer) gives the
/// share: the layer to dress it from; why it shows undressed (its box or the moves into it do
/// not fit the coordinates, the renderer refused its layer an image); or the failure that
/// stops its frame.
fn share_outcome<L>(
    drawn: Result<Option<L>, LayerFailed>,
) -> Result<Result<L, Undressed>, VkSmithayError> {
    match drawn {
        Ok(Some(layer)) => Ok(Ok(layer)),
        Ok(None) => Ok(Err(Undressed::Unplaced)),
        Err(LayerFailed::Refused(_)) => Ok(Err(Undressed::LayerRefused)),
        Err(LayerFailed::Failed(e)) => Err(e),
    }
}

impl Undressings {
    /// `window`'s (`id`'s) share of its frame at `scale` shows it without its decoration for
    /// `why`, or dressed (`None`): told once (DEBUG) for each reason while it stays undressed
    /// (no title). True if it was told now.
    fn tell(
        &mut self,
        window: &Window,
        id: WindowId,
        scale: Scale120,
        why: Option<Undressed>,
    ) -> bool {
        let Some(why) = why else {
            self.0.retain(|u| (u.id, u.scale) != (id, scale));
            return false;
        };
        if (self.0.iter()).any(|u| (u.id, u.scale, u.why) == (id, scale, why)) {
            return false;
        }
        self.0.push(Undressing {
            window: window.clone(),
            id,
            scale,
            why,
        });
        tracing::debug!(
            window = %id,
            reason = %why,
            "a decorated window's share shows it without its decoration"
        );
        true
    }

    /// Forgets what was told of the windows that went, and if `live` is known (the shares of
    /// windows' frames live now, each a window at a scale), of the others.
    fn sweep(&mut self, live: Option<&[(WindowId, Scale120)]>) {
        self.0.retain(|u| {
            u.window.alive() && live.is_none_or(|live| live.contains(&(u.id, u.scale)))
        });
    }
}

/// A failure to draw an offscreen before anything was submitted.
pub(super) fn render_error(e: impl std::error::Error + Send + Sync + 'static) -> FrameError {
    FrameError {
        error: PresentError::Render(Box::new(e)),
        client_buffers: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use koke_geom::{Rect, Size};
    use koke_render::EncodeDamage;
    use smithay::utils::Rectangle;

    use super::{Dressing, capture_corner, follow_layer, share_outcome};
    use crate::app::ui::paint::captures::Undressed;
    use crate::app::window_layers::LayerChange;
    use crate::app::window_layers::decorated::LayerFailed;
    use crate::capture::CaptureHistory;
    use crate::vk_smithay::VkSmithayError;
    use crate::vk_smithay::layer_store::LayerRevision;

    fn revision(content: u64) -> LayerRevision {
        LayerRevision {
            content,
            geometry: ((120, 60), 120),
            composition: 0,
            device: 1,
        }
    }

    fn size() -> Size<i32, koke_geom::Framebuffer> {
        Size::new(100, 50).expect("a size")
    }

    /// A window capture is told only what changed in the window's layer, moved into the
    /// capture's space (the window's geometry at its origin) and clipped to it.
    #[test]
    fn a_window_capture_is_told_the_layers_change_in_its_own_space() {
        let mut changes = CaptureHistory::new();
        let mut seen = None;
        let geometry = Rectangle::new((10, 5).into(), (100, 50).into());
        let first = LayerChange {
            from: 0,
            area: None,
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(1),
            &first,
            geometry,
            size(),
        );
        let shown = changes.now();
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(1),
            &first,
            geometry,
            size(),
        );
        assert_eq!(
            changes.since(Some(shown)),
            EncodeDamage::Partial(vec![]),
            "nothing changed"
        );

        let change = LayerChange {
            from: 1,
            area: Some(vec![
                Rectangle::new((20, 15).into(), (4, 4).into()),
                Rectangle::new((0, 0).into(), (5, 5).into()),
            ]),
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(2),
            &change,
            geometry,
            size(),
        );
        assert_eq!(
            changes.since(Some(shown)),
            EncodeDamage::Partial(vec![Rect::from_edges(10, 10, 14, 14).expect("a rect")]),
            "moved by the geometry's corner; the part outside the capture left out"
        );
    }

    /// The window's geometry moving inside its layer (a commit that sets it without a new
    /// buffer: the layer's revision stays) moves what the capture shows: all of it changed.
    #[test]
    fn a_window_capture_is_redrawn_whole_when_the_geometry_moves_in_the_layer() {
        let mut changes = CaptureHistory::new();
        let mut seen = None;
        let change = LayerChange {
            from: 0,
            area: None,
        };
        let geometry = Rectangle::new((10, 5).into(), (100, 50).into());
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(1),
            &change,
            geometry,
            size(),
        );
        let shown = changes.now();
        let moved = Rectangle::new((4, 5).into(), (100, 50).into());
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(1),
            &change,
            moved,
            size(),
        );
        assert_eq!(changes.since(Some(shown)), EncodeDamage::Full);
    }

    #[test]
    fn a_client_radius_change_damages_a_decorated_capture_without_surface_damage() {
        let mut changes = CaptureHistory::new();
        let mut seen = None;
        let geometry = Rectangle::new((3, 28).into(), (100, 50).into());
        let change = LayerChange {
            from: 0,
            area: Some(Vec::new()),
        };
        let first = LayerRevision {
            composition: 1,
            ..revision(1)
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Decorated,
            first,
            &change,
            geometry,
            size(),
        );
        let shown = changes.now();
        let changed = LayerRevision {
            composition: 2,
            ..first
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Decorated,
            changed,
            &change,
            geometry,
            size(),
        );
        assert_eq!(changes.since(Some(shown)), EncodeDamage::Full);
    }

    /// A change counted after one the capture did not see is all of it to the capture, and
    /// so is a change seen after the geometry moved.
    #[test]
    fn a_window_capture_that_missed_a_change_is_redrawn_whole() {
        let mut changes = CaptureHistory::new();
        let mut seen = None;
        let geometry = Rectangle::new((10, 5).into(), (100, 50).into());
        let area = Some(vec![Rectangle::new((20, 15).into(), (4, 4).into())]);
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(1),
            &LayerChange {
                from: 0,
                area: None,
            },
            geometry,
            size(),
        );
        let shown = changes.now();
        let missed = LayerChange {
            from: 2,
            area: area.clone(),
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(3),
            &missed,
            geometry,
            size(),
        );
        assert_eq!(changes.since(Some(shown)), EncodeDamage::Full, "missed 2");

        let shown = changes.now();
        let moved = Rectangle::new((4, 5).into(), (100, 50).into());
        let next = LayerChange { from: 3, area };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(4),
            &next,
            moved,
            size(),
        );
        assert_eq!(
            changes.since(Some(shown)),
            EncodeDamage::Full,
            "the geometry moved with the change"
        );
    }

    /// Claude's review of the step (3) and Codex's (4): a share's decorated layer that shows
    /// nothing because its box or the moves into it do not fit the coordinates says so, and one
    /// the renderer refused an image leaves the share undressed, drawn from the raw layer;
    /// any other failure stops the frame.
    #[test]
    fn a_shares_layer_refused_an_image_or_unplaced_leaves_the_share_undressed() {
        assert_eq!(share_outcome(Ok(Some(()))).ok(), Some(Ok(())), "dressed");
        assert_eq!(
            share_outcome::<()>(Ok(None)).ok(),
            Some(Err(Undressed::Unplaced)),
            "its box does not fit the coordinates"
        );
        let refused = LayerFailed::Refused(VkSmithayError::InvalidSize);
        assert_eq!(
            share_outcome::<()>(Err(refused)).ok(),
            Some(Err(Undressed::LayerRefused))
        );
        let failed = LayerFailed::Failed(VkSmithayError::InvalidSize);
        assert!(share_outcome::<()>(Err(failed)).is_err(), "another failure");
    }

    /// Codex's review of the step (6; J-11576) and of the fixup: a share undressed at one scale
    /// is told once for its reason, and a share of the same window dressed at another scale
    /// does not make it told again; once dressed at its own scale, an undressing is told anew.
    /// What was told lives while a share of the window's frame at that scale does: another
    /// share's end leaves it; once none lives (the last ended, or a reload to `"none"`), a
    /// later share is told again.
    #[cfg(feature = "testkit")]
    #[test]
    fn a_shares_undressing_is_told_once_for_each_scale() {
        use super::Undressings;
        use crate::app::window_layers::bent::testing::ssd;
        use crate::testkit::fixture::Fixture;

        let mut fixture = Fixture::new().expect("a fixture");
        let mut client = fixture.connect().expect("a client");
        let (_, id) = ssd(&mut fixture, &mut client, (64, 48));
        let window = (fixture.state().windows().get(id))
            .expect("the window")
            .window()
            .clone();
        let at = |wire| koke_geom::Scale120::from_wire(wire).expect("a scale");
        let (one, one_and_a_half) = (at(120), at(180));
        let why = Some(Undressed::OtherScale);
        let mut told = Undressings::default();
        assert!(told.tell(&window, id, one_and_a_half, why));
        assert!(!told.tell(&window, id, one_and_a_half, why), "once");
        assert!(!told.tell(&window, id, one, None), "dressed at 1");
        assert!(
            !told.tell(&window, id, one_and_a_half, why),
            "still told once at 1.5"
        );
        assert!(!told.tell(&window, id, one_and_a_half, None));
        assert!(
            told.tell(&window, id, one_and_a_half, why),
            "anew after it was dressed at its scale"
        );

        told.sweep(Some(&[(id, one_and_a_half)]));
        assert!(
            !told.tell(&window, id, one_and_a_half, why),
            "a share of its frame at 1.5 lives"
        );
        told.sweep(Some(&[(id, one)]));
        assert!(
            told.tell(&window, id, one_and_a_half, why),
            "none at 1.5 lived: a later share"
        );
    }

    /// Claude's review of the step (1; judgment-log 145's C8-1 rule): the capture's corner is
    /// the geometry's moved by the frame's band, in the layer's tree space and from the layer's
    /// corner; a corner or a crop past the coordinates is none, never an overflow.
    #[test]
    fn a_capture_corner_past_the_coordinates_is_none() {
        let band = Rect::new(
            koke_geom::Point::new(-5, -42),
            Size::new(106, 119).expect("a size"),
        )
        .expect("a rect");
        assert_eq!(
            capture_corner((10, 20).into(), band, (-3, -50).into()),
            Some(((5, -22).into(), koke_geom::Point::new(8, 28))),
            "the frame's corner, 8 px into the layer"
        );
        let edge = i32::MIN + 2;
        assert_eq!(
            capture_corner((edge, 0).into(), band, (edge, 0).into()),
            None,
            "the band left of the coordinates"
        );
        assert_eq!(
            capture_corner((0, 0).into(), Rect::from_size(size()), (i32::MIN, 0).into()),
            None,
            "the image's corner too far left of the geometry"
        );
    }

    /// Claude's review of the step (1): what changed in a layer whose capture's corner lies near
    /// the end of the coordinates is moved into the capture's space in i64: a rect that does not
    /// fit is left out, never an overflow.
    #[test]
    fn a_change_past_the_coordinates_is_left_out_of_the_captures_damage() {
        let mut changes = CaptureHistory::new();
        let mut seen = None;
        let geometry = Rectangle::new((i32::MIN + 2, 0).into(), (100, 50).into());
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(1),
            &LayerChange {
                from: 0,
                area: None,
            },
            geometry,
            size(),
        );
        let shown = changes.now();
        let change = LayerChange {
            from: 1,
            area: Some(vec![Rectangle::new((1, 0).into(), (4, 4).into())]),
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(2),
            &change,
            geometry,
            size(),
        );
        assert_eq!(changes.since(Some(shown)), EncodeDamage::Partial(vec![]));
    }

    /// Codex's review of the fixup's plan (F1): a change whose far edge lies past the
    /// coordinates once moved into the capture's space keeps the part inside the capture.
    #[test]
    fn a_change_partly_past_the_coordinates_keeps_its_part_inside_the_capture() {
        let mut changes = CaptureHistory::new();
        let mut seen = None;
        let geometry = Rectangle::new((-50, 0).into(), (100, 50).into());
        let first = LayerChange {
            from: 0,
            area: None,
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(1),
            &first,
            geometry,
            size(),
        );
        let shown = changes.now();
        let change = LayerChange {
            from: 1,
            area: Some(vec![Rectangle::new((0, 0).into(), (i32::MAX, 4).into())]),
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(2),
            &change,
            geometry,
            size(),
        );
        assert_eq!(
            changes.since(Some(shown)),
            EncodeDamage::Partial(vec![Rect::from_edges(50, 0, 100, 4).expect("a rect")])
        );
    }

    /// Judgment-log 144.3: a window capture that switches between its window's raw layer and
    /// its share's decorated layer (a window that dresses or undresses) is redrawn whole, even
    /// when the two layers' revisions are of the same numbers (their counts are their own: a
    /// raw and a decorated revision are never taken for each other, as judgment-log 142's
    /// thumbnails); back on the same layer, it is told only what changed again.
    #[test]
    fn a_window_capture_that_switches_between_its_raw_and_decorated_layer_is_redrawn_whole() {
        let mut changes = CaptureHistory::new();
        let mut seen = None;
        let geometry = Rectangle::new((10, 5).into(), (100, 50).into());
        let first = LayerChange {
            from: 0,
            area: None,
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(1),
            &first,
            geometry,
            size(),
        );
        let shown = changes.now();
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Decorated,
            revision(1),
            &first,
            geometry,
            size(),
        );
        assert_eq!(
            changes.since(Some(shown)),
            EncodeDamage::Full,
            "the same revision of the other layer"
        );

        let shown = changes.now();
        let change = LayerChange {
            from: 1,
            area: Some(vec![Rectangle::new((20, 15).into(), (4, 4).into())]),
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(2),
            &change,
            geometry,
            size(),
        );
        assert_eq!(
            changes.since(Some(shown)),
            EncodeDamage::Full,
            "a raw change after a decorated frame"
        );
        let shown = changes.now();
        let next = LayerChange {
            from: 2,
            area: Some(vec![Rectangle::new((20, 15).into(), (4, 4).into())]),
        };
        follow_layer(
            &mut changes,
            &mut seen,
            Dressing::Raw,
            revision(3),
            &next,
            geometry,
            size(),
        );
        assert_eq!(
            changes.since(Some(shown)),
            EncodeDamage::Partial(vec![Rect::from_edges(10, 10, 14, 14).expect("a rect")]),
            "the same layer again: what changed"
        );
    }
}

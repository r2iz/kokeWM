// SPDX-License-Identifier: GPL-3.0-or-later
//! The frame of the adapter: a thin caller that converts with `frame_ops` (and the Aero
//! calls with [`aero`]) and records.

pub(crate) mod aero;

use std::marker::PhantomData;
use std::sync::Once;

use koke_color::EncodePlan;
use koke_geom::{Framebuffer, Rect};
use koke_gpu::{DeviceId, SyncFile};
use koke_render::ops::{BlendMode, DrawOp, TextureColor};
use koke_render::{BackdropKey, FrameRecorder};
use koke_resource::census::Census;
use smithay::backend::allocator::Modifier;
use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Color32F, ContextId, Frame};
use smithay::utils::{Buffer, Physical, Point, Rectangle, Size, Transform};

use super::coverage::SceneFrame;
use super::error::VkSmithayError;
use super::fence::{VkFence, fence_to_wait};
use super::formats::{mem_row_bytes, shm_format};
use super::frame_ops::{
    self, FrameCall, FrameSpace, PlaneSource, TextureFilters, TextureInfo, backdrop_effect,
};
use super::renderer::capture::{self, CaptureImages, Riding};
use super::texture::{VkFramebuffer, VkTexture};
use super::texture_table::TextureTable;
use crate::capture::CaptureHistory;
use crate::elements::cursor::CursorOps;
use crate::elements::effect::{
    BackdropEffect, EffectOps, FillPaint, GlassBlur, MeshEffect, PlaneEffect, PlaneTexture,
    RoundedArea, SdfShape, ShapePlace, UserSecond, UserShade, UserSurface,
};
use crate::elements::fold::Piece;
use crate::elements::scanout::ScanoutOps;
use crate::elements::sky::SkyLook;
use crate::geom_bridge::buffer_size_from_smithay;
use crate::output::PresentError;

/// A frame being recorded on one output.
///
/// Each call converts with `frame_ops` and records the result both in `recorder` (the GPU
/// frame) and in `scene` (what the frame repairs). `finish` checks `scene`, which yields the
/// encode damage, before submitting with the scene's encode plan, and commits the checked
/// frame after a successful submission. A failed check or submission leaves the scene's
/// contents unknown, and dropping the frame without `finish` submits nothing and does the
/// same; the backdrops such a frame captured never draw. The renderer's pending fences
/// (`Renderer::wait`) are waited for by this frame and stay pending until it is submitted.
/// Textures are resolved through the renderer's table: a texture of another renderer is
/// `StaleTexture` and draws nothing. Between `CursorOps::begin_cursor` and `end_cursor` the
/// calls are the cursor's: they go to the recorder's cursor (koke-render's cursor tile), not
/// to the scene nor to its repair.
#[derive(Debug)]
pub(crate) struct VkFrame<'frame, 'buffer> {
    recorder: FrameRecorder<'frame>,
    /// The captures the frame carries, and what they need (ADR-010 decision 2).
    captures: FrameCaptures<'frame>,
    /// The cursor's draws, while they are recorded.
    cursor: Option<CursorDraws>,
    scene: SceneFrame<'frame>,
    textures: &'frame TextureTable<koke_render::Texture>,
    renderer_waits: &'frame mut Vec<SyncFile>,
    /// Where the submitted frame leaves the users' draws it drew (`VkRenderer::take_user_drawn`).
    user_drawn: &'frame mut Vec<koke_render::UserDrawKey>,
    /// The renderer's device, whose frames need no wait.
    device: DeviceId,
    target: PhantomData<&'frame VkFramebuffer<'buffer>>,
    space: FrameSpace,
    context_id: ContextId<VkTexture>,
    filters: TextureFilters,
    encode: EncodePlan,
    /// Whether the frame is post-processed (it then encodes all of its scene).
    warped: bool,
    /// How the draws mix with the scene, between `EffectOps::begin_blend` and `end_blend`.
    blend: Option<BlendMode>,
    /// What the draws are cut in, between `EffectOps::begin_pieces` and `end_pieces`.
    pieces: Option<Vec<koke_render::ops::Piece>>,
}

impl<'frame, 'buffer> VkFrame<'frame, 'buffer> {
    /// A frame of `device` in `space` that records into `recorder`, repairs `scene` and
    /// encodes with `encode` (all of it if `warped`: the recorder post-processes), sampling
    /// the textures of `textures` with `filters`, and carries `captures`. `recorder` already waits for copies of `renderer_waits`, which
    /// are cleared once the frame is submitted; the submission leaves the users' draws it drew
    /// in `user_drawn`.
    #[expect(
        clippy::too_many_arguments,
        reason = "the parts of a frame that VkRenderer::frame borrows and hands over"
    )]
    pub(super) fn new(
        recorder: FrameRecorder<'frame>,
        scene: SceneFrame<'frame>,
        textures: &'frame TextureTable<koke_render::Texture>,
        renderer_waits: &'frame mut Vec<SyncFile>,
        user_drawn: &'frame mut Vec<koke_render::UserDrawKey>,
        device: DeviceId,
        space: FrameSpace,
        context_id: ContextId<VkTexture>,
        filters: TextureFilters,
        encode: EncodePlan,
        warped: bool,
        captures: FrameCaptures<'frame>,
    ) -> Self {
        Self {
            warped,
            recorder,
            captures,
            cursor: None,
            scene,
            textures,
            renderer_waits,
            user_drawn,
            device,
            target: PhantomData,
            space,
            context_id,
            filters,
            encode,
            blend: None,
            pieces: None,
        }
    }

    /// Converts `call` and records what it draws.
    fn draw(&mut self, call: FrameCall<'_, koke_render::Texture>) {
        for op in self.space.ops(call, self.filters) {
            self.record(op);
        }
    }

    /// The source of a plane's `texture`, resolved through the renderer's table.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "the plane and shape elements are built by N3 (m4-plan wave 2), not yet by the product"
        )
    )]
    fn plane_source(
        &self,
        texture: PlaneTexture<'_, VkTexture>,
    ) -> Result<PlaneSource<koke_render::Texture>, VkSmithayError> {
        let tex = self.textures.resolve(texture.texture)?.clone();
        Ok(PlaneSource::of(texture, tex, texture.texture.info()))
    }

    /// The built-in draw of `source` on `surface`, which a user's shader draws as.
    fn user_surface(
        &self,
        source: PlaneSource<koke_render::Texture>,
        surface: &UserSurface,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Option<DrawOp<koke_render::Texture>> {
        let (space, filters) = (self.space, self.filters);
        match surface {
            UserSurface::Plane(effect) => space.plane_op(source, effect, dst, damage, filters),
            UserSurface::Mesh(effect) => space.mesh_op(source, effect, dst, damage, filters),
        }
    }

    /// Records the glass of `backdrop` that `drawn`, the draw of its mask, covers
    /// ([`aero::masked_glass_draw`]). As `draw_glass`: a blur of an unsubmitted frame or of
    /// another scene draws nothing (warned once), and the blur is counted drawn once something
    /// of it is.
    fn record_masked_glass(
        &mut self,
        backdrop: &VkBackdrop,
        drawn: Option<DrawOp<koke_render::Texture>>,
    ) {
        if self.recorder.backdrop_area(&backdrop.0).is_none() {
            static WARNED: Once = Once::new();
            WARNED.call_once(|| {
                tracing::warn!(
                    "a window's masked glass of an unsubmitted frame or of another scene draws \
                     nothing (warned once)"
                );
            });
            return;
        }
        if let Some(op) = drawn.and_then(|op| aero::masked_glass_draw(&backdrop.0, op)) {
            self.recorder.glass_drawn(&backdrop.0);
            self.record(op);
        }
    }

    /// `Frame::render_texture_from_to` with its samples read in `color`
    /// (`ColorRenderer::draw_surface_color`): a texture of another renderer is
    /// `StaleTexture` and draws nothing; the stand-in of a client dmabuf the renderer cannot
    /// draw ([`VkTexture::is_blank`]) draws opaque black at `alpha`.
    #[expect(
        clippy::too_many_arguments,
        reason = "Frame::render_texture_from_to's arguments and the color"
    )]
    pub(super) fn draw_texture(
        &mut self,
        texture: &VkTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        color: TextureColor,
    ) -> Result<(), VkSmithayError> {
        if texture.is_blank() {
            self.draw(FrameCall::Solid {
                dst,
                damage,
                color: Color32F::new(0.0, 0.0, 0.0, alpha),
            });
            return Ok(());
        }
        let tex = self.textures.resolve(texture)?.clone();
        self.draw(FrameCall::Texture {
            tex,
            info: texture.info(),
            src,
            dst,
            damage,
            opaque: opaque_regions,
            src_transform,
            alpha,
            color,
        });
        Ok(())
    }

    /// Records `op` (in the pieces set, mixed by the blend set, if any) in the cursor's draws
    /// while they are recorded, otherwise in both the GPU frame and the scene's repair.
    fn record(&mut self, op: DrawOp<koke_render::Texture>) {
        let op = aero::blended(self.blend, aero::in_pieces(self.pieces.as_deref(), op));
        match &mut self.cursor {
            Some(cursor) => cursor.ops.push(op),
            None => {
                self.scene.record(&op);
                self.recorder.record(op);
            }
        }
    }
}

/// What a frame needs of its scene and renderer for its captures: the scene's history of
/// changes, which the frame adds to, the captures it carries, and the captures' own images
/// and the census, which a drawn capture's readback counts in.
#[derive(Debug)]
pub(super) struct FrameCaptures<'frame> {
    pub(super) changes: &'frame mut CaptureHistory,
    pub(super) riding: Vec<Riding>,
    pub(super) images: &'frame mut CaptureImages,
    pub(super) census: Census,
}

/// The cursor's draws of a frame: its region on the framebuffer (empty if it lies off the
/// output), and its operations.
#[derive(Debug)]
struct CursorDraws {
    region: Rect<i32, Framebuffer>,
    ops: Vec<DrawOp<koke_render::Texture>>,
}

impl Frame for VkFrame<'_, '_> {
    type Error = VkSmithayError;
    type TextureId = VkTexture;

    fn context_id(&self) -> ContextId<VkTexture> {
        self.context_id.clone()
    }

    fn clear(
        &mut self,
        color: Color32F,
        at: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        self.draw(FrameCall::Clear { color, at });
        Ok(())
    }

    fn draw_solid(
        &mut self,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        color: Color32F,
    ) -> Result<(), VkSmithayError> {
        self.draw(FrameCall::Solid { dst, damage, color });
        Ok(())
    }

    fn render_texture_from_to(
        &mut self,
        texture: &VkTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
    ) -> Result<(), VkSmithayError> {
        self.draw_texture(
            texture,
            src,
            dst,
            damage,
            opaque_regions,
            src_transform,
            alpha,
            TextureColor::BLEND_SPACE,
        )
    }

    fn transformation(&self) -> Transform {
        self.space.render_transform
    }

    fn output_size(&self) -> Size<i32, Physical> {
        self.space.output_size
    }

    fn wait(&mut self, sync: &SyncPoint) -> Result<(), VkSmithayError> {
        if let Some(f) = fence_to_wait(sync, self.device)? {
            self.recorder.wait_for(f);
        }
        Ok(())
    }

    /// Checks that the frame repairs the scene, submits it, then records the scene as
    /// repaired and the renderer's pending fences as waited for. A frame that leaves an
    /// unknown scene unrepaired submits nothing and fails with `IncompleteSceneRepair`;
    /// Smithay then drops its damage state too. A failed submission keeps the uploads
    /// staged since the last submission for the next one (koke-render).
    ///
    /// The frame's changes go to the scene's history of changes first; the captures it
    /// carries are then encoded in its submission after the target, each answered once it
    /// was submitted (a failed frame drops them unanswered, for the next frame).
    fn finish(self) -> Result<SyncPoint, VkSmithayError> {
        let (encode, checked) = self
            .scene
            .check()
            .map_err(|_| VkSmithayError::IncompleteSceneRepair)?;
        // A post-processed frame encodes all of the scene (koke-render's `post_process`):
        // the buffers it encodes into change everywhere, as the captures' history says.
        let encode = if self.warped {
            koke_render::EncodeDamage::Full
        } else {
            encode
        };
        let FrameCaptures {
            changes,
            riding,
            images,
            census,
        } = self.captures;
        changes.push(encode.clone());
        let size = self.recorder.scene_size();
        let plans = capture::plan(changes, &riding, size);
        // An HDR output's scene holds values beyond SDR white.
        let hdr = self.encode.pq().is_some();
        let targets = capture::targets(&riding, &plans, self.recorder.cursor(), Some(self.encode));
        let mut encoded = match self.recorder.finish_with(encode, &self.encode, &targets) {
            Ok(encoded) => encoded,
            Err(e) => {
                drop(targets);
                capture::abandon(riding, images);
                return Err(e.into());
            }
        };
        drop(targets);
        checked.commit();
        self.renderer_waits.clear();
        *self.user_drawn = std::mem::take(&mut encoded.user_drawn);
        let fence = encoded.fence.clone();
        capture::answer(riding, plans, encoded, changes.now(), hdr, images, &census);
        Ok(SyncPoint::from(VkFence::from(fence)))
    }
}

/// Whether `e`, a frame's failure, is its blur images' memory running out (koke-render's
/// `RenderError::BlurImages`): the output's blur falls back to the tint
/// (`Effects::blur_allocation_failed`) and its next frame draws without it.
pub(crate) fn is_blur_allocation(e: &VkSmithayError) -> bool {
    matches!(
        e,
        VkSmithayError::Render(koke_render::RenderError::BlurImages(_))
    )
}

/// Whether `e`, the failure a presenter boxed, is its blur images' memory running out
/// ([`is_blur_allocation`]).
pub(crate) fn is_blur_allocation_failure(e: &(dyn std::error::Error + 'static)) -> bool {
    adapter_error(e).is_some_and(is_blur_allocation)
}

/// Whether a frame failed with `e` because the GPU device has every submit slot in flight:
/// nothing was submitted, and there is room again once the GPU is done with one.
pub(crate) fn is_gpu_busy(e: &PresentError) -> bool {
    use koke_render::RenderError;
    let PresentError::Render(e) = e else {
        return false;
    };
    matches!(
        adapter_error(&**e),
        Some(VkSmithayError::Render(RenderError::Gpu(
            koke_gpu::GpuError::Busy
        )))
    )
}

/// The adapter's error in `e`, a failure a presenter boxed: its own, or the one the damage
/// tracker's wraps.
fn adapter_error<'e>(e: &'e (dyn std::error::Error + 'static)) -> Option<&'e VkSmithayError> {
    use smithay::backend::renderer::damage::Error as DamageError;
    match e.downcast_ref::<DamageError<VkSmithayError>>() {
        Some(DamageError::Rendering(e)) => Some(e),
        _ => e.downcast_ref::<VkSmithayError>(),
    }
}

/// A backdrop captured by a frame of the adapter: a key of its output's `Backdrops`, resolved
/// when frames are finished (ADR-003 decision 2). Clones are the same backdrop; once every
/// clone is dropped (Smithay drops the effect's cache entry with the element), the next
/// finished frame of the output frees it.
#[derive(Clone, Debug)]
pub(crate) struct VkBackdrop(BackdropKey);

/// Framebuffer effects: a capture becomes a capture of the frame's recorder, a backdrop draw
/// a `DrawOp::Backdrop`; planes, crossfades and shapes become their `DrawOp`s through
/// `frame_ops`. A backdrop draws only once the frame that captured it was submitted
/// (or after the capture in that frame), and only on the output that captured it; otherwise
/// it draws nothing and repairs nothing, and the first such draw of the process is warned
/// about.
impl EffectOps for &mut VkFrame<'_, '_> {
    type Error = VkSmithayError;
    type Backdrop = VkBackdrop;
    type Texture = VkTexture;

    /// A texture of another renderer is `StaleTexture` and draws nothing, as in
    /// `render_texture_from_to`.
    fn draw_plane(
        &mut self,
        texture: PlaneTexture<'_, VkTexture>,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let source = self.plane_source(texture)?;
        if let Some(op) = (self.space).plane_op(source, effect, dst, damage, self.filters) {
            self.record(op);
        }
        Ok(())
    }

    fn draw_crossfade(
        &mut self,
        old: PlaneTexture<'_, VkTexture>,
        new: PlaneTexture<'_, VkTexture>,
        t: f32,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let (old, new) = (self.plane_source(old)?, self.plane_source(new)?);
        if let Some(op) = self
            .space
            .crossfade(old, new, t, effect, dst, damage, self.filters)
        {
            self.record(op);
        }
        Ok(())
    }

    fn draw_mesh(
        &mut self,
        texture: PlaneTexture<'_, VkTexture>,
        effect: &MeshEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let source = self.plane_source(texture)?;
        if let Some(op) = (self.space).mesh_op(source, effect, dst, damage, self.filters) {
            self.record(op);
        }
        Ok(())
    }

    /// The surface's draws, each a user draw of the shader (koke-render draws its fallback
    /// where the frame's lookup holds no pipeline of it).
    fn draw_user(
        &mut self,
        texture: PlaneTexture<'_, VkTexture>,
        second: UserSecond<'_, VkTexture, VkBackdrop>,
        surface: &UserSurface,
        shade: &UserShade,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let source = self.plane_source(texture)?;
        let second = match second {
            UserSecond::Clear => koke_render::ops::UserSecond::Clear,
            UserSecond::Texture(second) => {
                koke_render::ops::UserSecond::Texture(self.plane_source(second)?.tex)
            }
            UserSecond::Backdrop(backdrop) => {
                koke_render::ops::UserSecond::Backdrop(backdrop.0.clone())
            }
        };
        if let Some(op) = self.user_surface(source, surface, dst, damage) {
            self.record(frame_ops::user_draw(op, second, shade));
        }
        Ok(())
    }

    fn draw_sdf(
        &mut self,
        shape: &SdfShape,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        if let Some(op) = self.space.sdf(shape, place, dst, damage) {
            self.record(op);
        }
        Ok(())
    }

    fn capture_backdrop(
        &mut self,
        region: Rectangle<i32, Physical>,
        effect: BackdropEffect,
    ) -> Result<VkBackdrop, VkSmithayError> {
        let region = self.space.capture_region(region);
        Ok(VkBackdrop(
            self.recorder.capture(region, backdrop_effect(effect)),
        ))
    }

    fn draw_backdrop(
        &mut self,
        backdrop: &VkBackdrop,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        // Only what the backdrop draws is recorded, so that the scene's repair counts no
        // pixel it leaves as it was.
        let Some(area) = self.recorder.backdrop_area(&backdrop.0) else {
            // Smithay captures again after a failed frame, and the render state gives every
            // backdrop a new element after an invalidation, so this is a broken rule.
            static WARNED: Once = Once::new();
            WARNED.call_once(|| {
                tracing::warn!(
                    "a backdrop of an unsubmitted frame or of another scene draws nothing \
                     (warned once)"
                );
            });
            return Ok(());
        };
        if let Some(place) = self.space.backdrop_draw(dst, damage, area) {
            self.record(DrawOp::Backdrop {
                key: backdrop.0.clone(),
                dst: place.dst,
                damage: place.damage,
            });
        }
        Ok(())
    }

    /// A glass that lies off the output is captured as an empty region: its blur draws
    /// nothing.
    fn glass(
        &mut self,
        glass: &GlassBlur,
        below: &[Rectangle<i32, Physical>],
    ) -> Result<VkBackdrop, VkSmithayError> {
        let key = match aero::glass(&self.space, glass) {
            Some(g) => {
                let below = aero::below(&self.space, below);
                self.recorder.glass(&g, &below)
            }
            None => {
                let nowhere = self.space.capture_region(glass.region);
                self.recorder.capture(
                    nowhere,
                    koke_render::ops::BackdropEffect::Blur(aero::filter(glass)),
                )
            }
        };
        Ok(VkBackdrop(key))
    }

    /// koke-render's kept blur of the glass (`FrameRecorder::glass_kept`); a glass that lies
    /// off the output has none.
    fn glass_kept(
        &mut self,
        glass: &GlassBlur,
        changed_below: bool,
    ) -> Result<Option<VkBackdrop>, VkSmithayError> {
        Ok(aero::glass(&self.space, glass)
            .and_then(|g| self.recorder.glass_kept(&g, changed_below))
            .map(VkBackdrop))
    }

    fn holds(&self, backdrop: &VkBackdrop) -> bool {
        self.recorder.holds(&backdrop.0)
    }

    /// As `draw_backdrop`: a blur of an unsubmitted frame or of another scene draws
    /// nothing (warned once).
    fn draw_glass(
        &mut self,
        backdrop: &VkBackdrop,
        area: &RoundedArea,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let Some(drawn) = self.recorder.backdrop_area(&backdrop.0) else {
            static WARNED: Once = Once::new();
            WARNED.call_once(|| {
                tracing::warn!(
                    "a glass of an unsubmitted frame or of another scene draws nothing \
                     (warned once)"
                );
            });
            return Ok(());
        };
        // A frame that did not capture the glass draws its earlier blur: counted (G4-6), once
        // it draws something of it (damage in the glass's read margin alone draws nothing:
        // judgment-log 145).
        if let Some(op) =
            aero::glass_draw(&self.space, &backdrop.0, drawn, area, place, dst, damage)
        {
            self.recorder.glass_drawn(&backdrop.0);
            self.record(op);
        }
        Ok(())
    }

    fn draw_mesh_glass(
        &mut self,
        backdrop: &VkBackdrop,
        mask: PlaneTexture<'_, VkTexture>,
        effect: &MeshEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let source = self.plane_source(mask)?;
        let mesh = (self.space).mesh_op(source, effect, dst, damage, self.filters);
        self.record_masked_glass(backdrop, mesh);
        Ok(())
    }

    fn draw_shaded_glass(
        &mut self,
        backdrop: &VkBackdrop,
        mask: PlaneTexture<'_, VkTexture>,
        surface: &UserSurface,
        shade: &UserShade,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let source = self.plane_source(mask)?;
        let clear = koke_render::ops::UserSecond::Clear;
        let drawn = (self.user_surface(source, surface, dst, damage))
            .map(|op| frame_ops::user_draw(op, clear, shade));
        self.record_masked_glass(backdrop, drawn);
        Ok(())
    }

    /// An image of another renderer is `StaleTexture` and draws nothing.
    fn draw_fill(
        &mut self,
        paint: FillPaint<'_, VkTexture>,
        area: &RoundedArea,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let textures = self.textures;
        let paint = aero::ResolvedFill::of(paint, |t: &VkTexture| {
            Ok::<_, VkSmithayError>((textures.resolve(t)?.clone(), t.info()))
        })?;
        if let Some(op) = aero::fill(&self.space, paint, area, place, dst, damage, self.filters) {
            self.record(op);
        }
        Ok(())
    }

    /// A texture of another renderer is `StaleTexture` and draws nothing.
    fn draw_sky(
        &mut self,
        texture: &VkTexture,
        look: &SkyLook,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let tex = self.textures.resolve(texture)?.clone();
        if let Some(op) = self.space.sky(tex, look, dst, damage) {
            self.record(op);
        }
        Ok(())
    }

    /// The copy of what lies under the node is a capture of this frame (`Copy`); a target of
    /// another renderer is `StaleTexture` and is not filled.
    fn draw_user_fill(
        &mut self,
        target: &VkTexture,
        fill: &koke_render::UserFillDraw,
        backdrop: Rectangle<i32, Physical>,
    ) -> Result<(), VkSmithayError> {
        let target = self.textures.resolve(target)?.clone();
        let region = self.space.capture_region(backdrop);
        let key = self
            .recorder
            .capture(region, koke_render::ops::BackdropEffect::Copy);
        self.recorder.draw_user_fill(&target, *fill, Some(key))?;
        Ok(())
    }

    fn begin_blend(&mut self, blend: BlendMode) {
        self.blend = Some(blend);
    }

    fn end_blend(&mut self) {
        self.blend = None;
    }

    fn begin_pieces(&mut self, pieces: &[Piece]) {
        self.pieces = Some(self.space.pieces(pieces).unwrap_or_default());
    }

    fn end_pieces(&mut self) {
        self.pieces = None;
    }
}

/// What only the scanout shows: recorded into the frame's scanout operations (koke-render's
/// `FrameRecorder::draw_on_scanout`), drawn on the output's buffer after its encode, not
/// into the scene nor its repair.
impl ScanoutOps for &mut VkFrame<'_, '_> {
    type Error = VkSmithayError;
    type Texture = VkTexture;

    fn draw_on_scanout(
        &mut self,
        shape: &SdfShape,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        if let Some(op) = self.space.shape_on_scanout(shape, dst, damage) {
            self.recorder.draw_on_scanout(op);
        }
        Ok(())
    }

    /// A texture of another renderer is `StaleTexture` and draws nothing.
    fn draw_texture_on_scanout(
        &mut self,
        texture: &VkTexture,
        at: Point<i32, Physical>,
        tint: Color32F,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let tex = self.textures.resolve(texture)?.clone();
        let size = texture.info().size;
        let place = Rectangle::new(at, (size.w, size.h).into());
        if let Some(op) = (self.space).texture_on_scanout(tex, place, tint, dst, damage) {
            self.recorder.draw_on_scanout(op);
        }
        Ok(())
    }
}

/// The cursor's draws: recorded into the frame's cursor (koke-render's
/// `FrameRecorder::draw_cursor`), not into the scene nor its repair.
impl CursorOps for &mut VkFrame<'_, '_> {
    type Error = VkSmithayError;

    fn begin_cursor(&mut self, region: Rectangle<i32, Physical>) -> Result<(), VkSmithayError> {
        self.cursor = Some(CursorDraws {
            region: self.space.capture_region(region),
            ops: Vec::new(),
        });
        Ok(())
    }

    fn end_cursor(&mut self) -> Result<(), VkSmithayError> {
        if let Some(cursor) = self.cursor.take()
            && !cursor.region.is_empty()
        {
            self.recorder.draw_cursor(cursor.region, cursor.ops);
        }
        Ok(())
    }

    fn draw_pixels(
        &mut self,
        pixels: &MemoryBuffer,
        at: Point<i32, Physical>,
    ) -> Result<(), VkSmithayError> {
        let (format, size) = (pixels.format(), pixels.size());
        let layout = shm_format(format).ok_or(VkSmithayError::UnsupportedFormat {
            fourcc: format,
            modifier: Modifier::Linear,
        })?;
        let tex = self.recorder.compositor_texture(
            layout,
            buffer_size_from_smithay(size).map_err(|_| VkSmithayError::InvalidSize)?,
            mem_row_bytes(size.w)?,
            pixels,
        )?;
        let dst = Rectangle::new(at, (size.w, size.h).into());
        self.draw(FrameCall::Texture {
            tex,
            info: TextureInfo::new(size, Some(format), false),
            src: Rectangle::from_size(size.to_f64()),
            dst,
            damage: &[Rectangle::from_size(dst.size)],
            opaque: &[],
            src_transform: Transform::Normal,
            alpha: 1.0,
            color: TextureColor::BLEND_SPACE,
        });
        Ok(())
    }
}

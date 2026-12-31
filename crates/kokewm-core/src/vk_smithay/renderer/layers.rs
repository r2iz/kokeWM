// SPDX-License-Identifier: GPL-3.0-or-later
//! The layer view of the renderer (ADR-003's M4 addendum, 1 and 2): what Smithay's elements
//! draw a layer's contents through. It imports as an output's view does (the same context,
//! so the same surface textures), and its frames draw on a whole layer image in the image's
//! own coordinates: elements whose `draw` is called directly, with no output's damage
//! tracker to skip or clip them. A frame's `finish` queues the draw on koke-render, where the
//! next submission records it after its uploads; it submits nothing itself.
//! [`LayerRenderer::draw_whole`] draws a layer so: every element whole, back to front.
//!
//! Its frames take the effect operations a window's bent layer draws its UI decoration with
//! (m6-plan U9: shapes, planes, meshes, fills and blends, in the layer's own coordinates).
//! A layer has no backdrop: a capture, a glass and their draws draw nothing there, and it
//! draws no cursor.

use smithay::backend::allocator::Fourcc;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::renderer::element::RenderElement;
use smithay::backend::renderer::element::memory::MemoryBuffer;
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::utils::Buffer as ClientBuffer;
use smithay::backend::renderer::{
    Color32F, ContextId, DebugFlags, Frame, ImportDma, ImportDmaWl, ImportMem, ImportMemWl,
    Renderer, RendererSuper, Texture, TextureFilter,
};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Buffer, Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::compositor::SurfaceData;
use smithay::wayland::dmabuf::get_dmabuf;

use koke_render::ops::TextureColor;

use super::VkRenderer;
use super::generation::OffscreenImage;
use crate::elements::color::ColorRenderer;
use crate::elements::cursor::CursorOps;
use crate::elements::effect::{
    BackdropEffect, EffectOps, EffectRenderer, FillPaint, GlassBlur, MeshEffect, PlaneEffect,
    PlaneTexture, RoundedArea, SdfShape, ShapePlace, UserSecond, UserShade, UserSurface,
};
use crate::elements::fold::Piece;
use crate::elements::scanout::ScanoutOps;
use crate::elements::sky::SkyLook;
use crate::vk_smithay::error::VkSmithayError;
use crate::vk_smithay::formats::mem_formats;
use crate::vk_smithay::frame::aero;
use crate::vk_smithay::frame_ops::{FrameCall, FrameSpace, PlaneSource};
use crate::vk_smithay::texture::VkTexture;

impl VkRenderer {
    /// The view that draws layers' contents.
    pub(crate) fn layer_view(&mut self) -> LayerRenderer<'_> {
        LayerRenderer { vk: self }
    }
}

/// What a layer frame draws on: a layer image of the renderer, and the client buffers the
/// draw reads (the elements' buffers), which the renderer holds from the queued draw until
/// a submission records it.
#[derive(Debug)]
pub(crate) struct LayerTarget {
    image: OffscreenImage,
    inputs: Vec<ClientBuffer>,
    /// The draw its last frame queued.
    queued: Option<koke_render::OffscreenDraw>,
}

impl LayerTarget {
    /// The layer `image`, drawn by elements that read the client buffers `inputs`.
    pub(crate) fn new(image: OffscreenImage, inputs: Vec<ClientBuffer>) -> Self {
        Self {
            image,
            inputs,
            queued: None,
        }
    }

    /// The draw its last finished frame queued.
    pub(crate) fn queued(&self) -> Option<koke_render::OffscreenDraw> {
        self.queued
    }
}

impl Texture for LayerTarget {
    fn width(&self) -> u32 {
        self.image.texture().width()
    }

    fn height(&self) -> u32 {
        self.image.texture().height()
    }

    fn format(&self) -> Option<Fourcc> {
        self.image.texture().format()
    }
}

/// The renderer seen by the elements of a layer: borrows the renderer only.
#[derive(Debug)]
pub(crate) struct LayerRenderer<'a> {
    vk: &'a mut VkRenderer,
}

impl<'a> LayerRenderer<'a> {
    /// The renderer it borrows (for what the elements made through it need of it: a layer's
    /// image, while they live).
    pub(crate) fn renderer(&mut self) -> &mut VkRenderer {
        self.vk
    }

    /// Draws `elements` (front to back) whole into the layer `target`, whose pixel (0, 0)
    /// shows their physical point `origin` at `scale`: each element's `draw` called
    /// directly, back to front, with all of its geometry as damage and no opaque region (no
    /// output's damage tracker skips one that no output shows or clips it; ADR-003's M4
    /// addendum, 4). The draw is queued for the next submission, with the target's client
    /// buffers held until one records it; returns it.
    pub(crate) fn draw_whole<E>(
        &mut self,
        mut target: LayerTarget,
        origin: Point<i32, Physical>,
        scale: Scale<f64>,
        elements: &[E],
    ) -> Result<koke_render::OffscreenDraw, VkSmithayError>
    where
        E: RenderElement<LayerRenderer<'a>>,
    {
        let size = (target.width() as i32, target.height() as i32);
        let mut frame = self.render(&mut target, size.into(), Transform::Normal)?;
        for element in elements.iter().rev() {
            let geometry = element.geometry(scale);
            let dst = Rectangle::new(geometry.loc - origin, geometry.size);
            let damage = [Rectangle::from_size(geometry.size)];
            element.draw(&mut frame, element.src(), dst, &damage, &[], None)?;
        }
        let _ = frame.finish()?;
        Ok(target
            .queued()
            .expect("a finished layer frame queued its draw"))
    }
}

impl RendererSuper for LayerRenderer<'_> {
    type Error = VkSmithayError;
    type TextureId = VkTexture;
    type Framebuffer<'buffer> = LayerTarget;
    type Frame<'frame, 'buffer>
        = LayerFrame<'frame>
    where
        'buffer: 'frame,
        Self: 'frame;
}

impl Renderer for LayerRenderer<'_> {
    fn context_id(&self) -> ContextId<VkTexture> {
        self.vk.context_id()
    }

    fn downscale_filter(&mut self, filter: TextureFilter) -> Result<(), VkSmithayError> {
        self.vk.filters_mut().downscale = filter;
        Ok(())
    }

    fn upscale_filter(&mut self, filter: TextureFilter) -> Result<(), VkSmithayError> {
        self.vk.filters_mut().upscale = filter;
        Ok(())
    }

    fn set_debug_flags(&mut self, flags: DebugFlags) {
        self.vk.set_debug_flags(flags);
    }

    fn debug_flags(&self) -> DebugFlags {
        self.vk.debug_flags()
    }

    /// A frame over the whole layer image in its own coordinates; `output_size` and
    /// `dst_transform` are ignored (a layer has no output). `NotALayer` for a snapshot's
    /// image, `StaleTexture` for an image of another renderer.
    fn render<'frame, 'buffer>(
        &'frame mut self,
        framebuffer: &'frame mut LayerTarget,
        _output_size: Size<i32, Physical>,
        _dst_transform: Transform,
    ) -> Result<LayerFrame<'frame>, VkSmithayError>
    where
        'buffer: 'frame,
    {
        if framebuffer.image.kind() != koke_render::OffscreenKind::Layer {
            return Err(VkSmithayError::NotALayer);
        }
        self.vk.textures.resolve(framebuffer.image.texture())?;
        let size = framebuffer.image.texture().info().size;
        Ok(LayerFrame {
            space: FrameSpace {
                output_size: (size.w, size.h).into(),
                render_transform: Transform::Normal,
            },
            target: framebuffer,
            ops: Vec::new(),
            blend: None,
            pieces: None,
            vk: self.vk,
        })
    }

    fn wait(&mut self, sync: &SyncPoint) -> Result<(), VkSmithayError> {
        self.vk.wait(sync)
    }

    fn cleanup_texture_cache(&mut self) -> Result<(), VkSmithayError> {
        self.vk.sweep_caches();
        Ok(())
    }
}

impl ImportMem for LayerRenderer<'_> {
    fn import_memory(
        &mut self,
        data: &[u8],
        format: Fourcc,
        size: Size<i32, Buffer>,
        flipped: bool,
    ) -> Result<VkTexture, VkSmithayError> {
        self.vk.import_memory(data, format, size, flipped)
    }

    fn update_memory(
        &mut self,
        texture: &VkTexture,
        data: &[u8],
        region: Rectangle<i32, Buffer>,
    ) -> Result<(), VkSmithayError> {
        self.vk.update_memory(texture, data, region)
    }

    fn mem_formats(&self) -> Box<dyn Iterator<Item = Fourcc>> {
        Box::new(mem_formats())
    }
}

impl ImportMemWl for LayerRenderer<'_> {
    fn import_shm_buffer(
        &mut self,
        buffer: &WlBuffer,
        surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, Buffer>],
    ) -> Result<VkTexture, VkSmithayError> {
        self.vk.import_shm(buffer, surface, damage)
    }
}

impl ImportDma for LayerRenderer<'_> {
    fn dmabuf_formats(&self) -> FormatSet {
        self.vk.dmabuf_formats()
    }

    fn import_dmabuf(
        &mut self,
        dmabuf: &Dmabuf,
        _damage: Option<&[Rectangle<i32, Buffer>]>,
    ) -> Result<VkTexture, VkSmithayError> {
        self.vk.dmabuf_texture(dmabuf)
    }
}

impl ImportDmaWl for LayerRenderer<'_> {
    /// Also forgets `surface`'s persistent shm texture, as the output's view does.
    fn import_dma_buffer(
        &mut self,
        buffer: &WlBuffer,
        surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, Buffer>],
    ) -> Result<VkTexture, VkSmithayError> {
        if let Some(surface) = surface {
            self.vk.surface_imported_as_dmabuf(surface);
        }
        let dmabuf = get_dmabuf(buffer).map_err(|_| VkSmithayError::NotADmabuf)?;
        self.import_dmabuf(dmabuf, Some(damage))
    }
}

/// The whole redraw of a layer being recorded: its operations in the layer's own
/// coordinates. `finish` queues it on koke-render for the next submission, with the client
/// buffers it reads; dropping it queues nothing.
#[derive(Debug)]
pub(crate) struct LayerFrame<'frame> {
    vk: &'frame mut VkRenderer,
    target: &'frame mut LayerTarget,
    space: FrameSpace,
    ops: Vec<koke_render::ops::DrawOp<koke_render::Texture>>,
    /// How the draws mix with the layer, between `EffectOps::begin_blend` and `end_blend`.
    blend: Option<koke_render::ops::BlendMode>,
    /// What the draws are cut in, between `EffectOps::begin_pieces` and `end_pieces`.
    pieces: Option<Vec<koke_render::ops::Piece>>,
}

impl LayerFrame<'_> {
    fn draw(&mut self, call: FrameCall<'_, koke_render::Texture>) {
        let filters = *self.vk.filters_mut();
        let ops = self.space.ops(call, filters);
        self.record(ops);
    }

    /// Records `ops`, in the pieces set and mixed by the blend set, if any.
    fn record(
        &mut self,
        ops: impl IntoIterator<Item = koke_render::ops::DrawOp<koke_render::Texture>>,
    ) {
        let (blend, pieces) = (self.blend, self.pieces.as_deref());
        let drawn = |op| aero::blended(blend, aero::in_pieces(pieces, op));
        self.ops.extend(ops.into_iter().map(drawn));
    }

    /// The source of a plane's `texture`, resolved through the renderer's table.
    fn plane_source(
        &self,
        texture: PlaneTexture<'_, VkTexture>,
    ) -> Result<PlaneSource<koke_render::Texture>, VkSmithayError> {
        let tex = self.vk.textures.resolve(texture.texture)?.clone();
        Ok(PlaneSource::of(texture, tex, texture.texture.info()))
    }

    /// `Frame::render_texture_from_to` with its samples read in `color`; the stand-in of a
    /// client dmabuf the renderer cannot draw draws opaque black at `alpha`.
    #[expect(
        clippy::too_many_arguments,
        reason = "Frame::render_texture_from_to's arguments and the color"
    )]
    fn draw_texture(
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
        let tex = self.vk.textures.resolve(texture)?.clone();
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
}

/// A layer draws its color-managed surfaces decoded (m5b-plan 4.2 step 4: the layer is the
/// same on every output, adapted where it is sampled).
impl ColorRenderer for LayerRenderer<'_> {
    fn draw_surface_color<'f, 'b>(
        frame: &mut LayerFrame<'f>,
        texture: &VkTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        color: TextureColor,
    ) -> Result<(), VkSmithayError>
    where
        'b: 'f,
    {
        frame.draw_texture(
            texture,
            src,
            dst,
            damage,
            opaque_regions,
            src_transform,
            alpha,
            color,
        )
    }
}

impl Frame for LayerFrame<'_> {
    type Error = VkSmithayError;
    type TextureId = VkTexture;

    fn context_id(&self) -> ContextId<VkTexture> {
        self.vk.context_id()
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
        Transform::Normal
    }

    fn output_size(&self) -> Size<i32, Physical> {
        self.space.output_size
    }

    fn wait(&mut self, sync: &SyncPoint) -> Result<(), VkSmithayError> {
        self.vk.wait(sync)
    }

    /// Queues the draw for the next submission, replacing a pending draw of the same layer,
    /// with the target's client buffers held until a submission records it. The sync point
    /// is already signaled: the draw completes with that submission.
    fn finish(self) -> Result<SyncPoint, VkSmithayError> {
        let inputs = std::mem::take(&mut self.target.inputs);
        let draw = self
            .vk
            .queue_layer_draw(&self.target.image, self.ops, inputs)?;
        self.target.queued = Some(draw);
        Ok(SyncPoint::signaled())
    }
}

/// A backdrop of a layer's frame: a layer has none, so it draws nothing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NoBackdrop;

/// The effect operations of a layer (m6-plan U9: a window's bent layer draws its UI
/// decoration through them), in the layer's own coordinates; no backdrop and no cursor.
impl EffectRenderer for LayerRenderer<'_> {
    type Backdrop = NoBackdrop;
    type Ops<'a, 'f, 'b>
        = &'a mut LayerFrame<'f>
    where
        Self: 'f,
        'b: 'f,
        'f: 'a;

    fn effects<'a, 'f, 'b>(frame: &'a mut LayerFrame<'f>) -> &'a mut LayerFrame<'f>
    where
        'b: 'f,
    {
        frame
    }
}

/// As the output frame's (`vk_smithay::frame`), but a capture or a glass captures nothing and
/// its draw draws nothing: a layer is drawn before any output's scene, with nothing under
/// it to read. A texture of another renderer is `StaleTexture`: the draw fails, and the
/// window's bent layer is not had (`attach_bent` draws it as before, warned of once).
impl EffectOps for &mut LayerFrame<'_> {
    type Error = VkSmithayError;
    type Backdrop = NoBackdrop;
    type Texture = VkTexture;

    fn capture_backdrop(
        &mut self,
        _region: Rectangle<i32, Physical>,
        _effect: BackdropEffect,
    ) -> Result<NoBackdrop, VkSmithayError> {
        Ok(NoBackdrop)
    }

    fn draw_backdrop(
        &mut self,
        _backdrop: &NoBackdrop,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        Ok(())
    }

    fn draw_plane(
        &mut self,
        texture: PlaneTexture<'_, VkTexture>,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let source = self.plane_source(texture)?;
        let filters = *self.vk.filters_mut();
        let ops = self.space.plane(source, effect, dst, damage, filters);
        self.record(ops);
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
        let filters = *self.vk.filters_mut();
        let ops = self
            .space
            .crossfade(old, new, t, effect, dst, damage, filters);
        self.record(ops);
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
        let filters = *self.vk.filters_mut();
        let ops = self.space.mesh(source, effect, dst, damage, filters);
        self.record(ops);
        Ok(())
    }

    /// The surface's draws, each a user draw of the shader with binding 1 transparent (a
    /// layer has no backdrop; m7-plan 4.7, J-7313): koke-render draws its fallback where the
    /// submission that records the layer is no frame's, or its frame holds no pipeline of it
    /// or its common budget refuses it.
    fn draw_user(
        &mut self,
        texture: PlaneTexture<'_, VkTexture>,
        _second: UserSecond<'_, VkTexture, NoBackdrop>,
        surface: &UserSurface,
        shade: &UserShade,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let source = self.plane_source(texture)?;
        let filters = *self.vk.filters_mut();
        let ops = match surface {
            UserSurface::Plane(effect) => self.space.plane(source, effect, dst, damage, filters),
            UserSurface::Mesh(effect) => self.space.mesh(source, effect, dst, damage, filters),
        };
        let clear = || koke_render::ops::UserSecond::Clear;
        self.record(
            ops.into_iter()
                .map(|op| crate::vk_smithay::frame_ops::user_draw(op, clear(), shade)),
        );
        Ok(())
    }

    fn draw_sdf(
        &mut self,
        shape: &SdfShape,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let ops = self.space.sdf(shape, place, dst, damage);
        self.record(ops);
        Ok(())
    }

    fn glass(
        &mut self,
        _glass: &GlassBlur,
        _below: &[Rectangle<i32, Physical>],
    ) -> Result<NoBackdrop, VkSmithayError> {
        Ok(NoBackdrop)
    }

    /// A layer has nothing under it, and keeps no blur.
    fn glass_kept(
        &mut self,
        _glass: &GlassBlur,
        _changed_below: bool,
    ) -> Result<Option<NoBackdrop>, VkSmithayError> {
        Ok(None)
    }

    fn holds(&self, _backdrop: &NoBackdrop) -> bool {
        true
    }

    fn draw_glass(
        &mut self,
        _backdrop: &NoBackdrop,
        _area: &RoundedArea,
        _place: &ShapePlace,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        Ok(())
    }

    /// A layer has nothing under it to blur.
    fn draw_mesh_glass(
        &mut self,
        _backdrop: &NoBackdrop,
        _mask: PlaneTexture<'_, VkTexture>,
        _effect: &MeshEffect,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        Ok(())
    }

    /// A layer has nothing under it to blur.
    fn draw_shaded_glass(
        &mut self,
        _backdrop: &NoBackdrop,
        _mask: PlaneTexture<'_, VkTexture>,
        _surface: &UserSurface,
        _shade: &UserShade,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        Ok(())
    }

    fn draw_fill(
        &mut self,
        paint: FillPaint<'_, VkTexture>,
        area: &RoundedArea,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        let textures = &self.vk.textures;
        let paint = aero::ResolvedFill::of(paint, |t: &VkTexture| {
            Ok::<_, VkSmithayError>((textures.resolve(t)?.clone(), t.info()))
        })?;
        let filters = *self.vk.filters_mut();
        if let Some(op) = aero::fill(&self.space, paint, area, place, dst, damage, filters) {
            self.record([op]);
        }
        Ok(())
    }

    /// A layer is a window's: no sky lies behind it.
    fn draw_sky(
        &mut self,
        _texture: &VkTexture,
        _look: &SkyLook,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        Ok(())
    }

    /// A layer has no backdrop: the fill is queued for the next frame's submission (recorded
    /// before the layers), binding 1 reading the transparent image (m7-plan 4.7).
    fn draw_user_fill(
        &mut self,
        target: &VkTexture,
        fill: &koke_render::UserFillDraw,
        _backdrop: Rectangle<i32, Physical>,
    ) -> Result<(), VkSmithayError> {
        self.vk.queue_ui_fill(target, *fill)
    }

    fn begin_blend(&mut self, blend: koke_render::ops::BlendMode) {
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

/// A layer is no output's buffer: what only the scanout shows draws nothing there.
impl ScanoutOps for &mut LayerFrame<'_> {
    type Error = VkSmithayError;
    type Texture = VkTexture;

    fn draw_texture_on_scanout(
        &mut self,
        _texture: &VkTexture,
        _at: Point<i32, Physical>,
        _tint: Color32F,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        Ok(())
    }

    fn draw_on_scanout(
        &mut self,
        _shape: &SdfShape,
        _dst: Rectangle<i32, Physical>,
        _damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), VkSmithayError> {
        Ok(())
    }
}

/// A layer draws no cursor: its elements never begin one.
impl CursorOps for &mut LayerFrame<'_> {
    type Error = VkSmithayError;

    fn begin_cursor(&mut self, _region: Rectangle<i32, Physical>) -> Result<(), VkSmithayError> {
        Ok(())
    }

    fn end_cursor(&mut self) -> Result<(), VkSmithayError> {
        Ok(())
    }

    fn draw_pixels(
        &mut self,
        _pixels: &MemoryBuffer,
        _at: Point<i32, Physical>,
    ) -> Result<(), VkSmithayError> {
        Ok(())
    }
}

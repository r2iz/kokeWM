// SPDX-License-Identifier: GPL-3.0-or-later
//! A Smithay renderer that draws nothing and records every frame operation, bind and import
//! for assertions.
//!
//! Each finished frame completes at the next point of the renderer's own timeline
//! (1, 2, …), carried by a [`RecordingFence`]; tests complete points with a
//! `ManualCompletion`. A renderer made with [`RecordingRenderer::on_gpu`] submits its
//! frames to a [`FakeGpu`] instead, from the fake device's last point on, and can lose that
//! device at a chosen frame ([`RecordingRenderer::lose_at_finish`]). The fence itself is
//! signaled and cannot be exported, unless the test asks for pending fences with
//! [`RecordingRenderer::set_fence_kind`].
//!
//! A recorded frame keeps every argument of its calls and its space, so tests can convert
//! it as the adapter does and draw it on the CPU reference.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the effect operations are reached only through elements that production code does not render before M1a"
    )
)]

use std::os::fd::OwnedFd;
use std::rc::Rc;

use koke_render::ops::{BlendMode, TextureColor};
use koke_resource::retire::GpuPoint;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use smithay::{
    backend::{
        allocator::{Buffer as _, Format, Fourcc, dmabuf::Dmabuf, format::FormatSet},
        renderer::{
            Bind, Color32F, ContextId, DebugFlags, Frame, ImportDma, ImportDmaWl, ImportMem,
            ImportMemWl, Renderer, RendererSuper, Texture, TextureFilter,
            element::memory::MemoryBuffer,
            sync::{Fence, Interrupted, SyncPoint},
        },
    },
    reexports::wayland_server::protocol::{wl_buffer::WlBuffer, wl_shm},
    utils::{Buffer, Physical, Point, Rectangle, Size, Transform},
    wayland::{
        compositor::SurfaceData,
        shm::{BufferAccessError, shm_format_to_fourcc, with_buffer_contents},
    },
};

use super::fake_gpu::FakeGpu;
use super::fake_scene::FakeOutputScene;
use crate::app::completion::GpuTimeline;
use crate::elements::color::ColorRenderer;
use crate::elements::cursor::CursorOps;
use crate::elements::effect::{
    BackdropEffect, EffectOps, EffectRenderer, FillPaint, GlassBlur, GradientFill, MeshEffect,
    PlaneEffect, PlaneTexture, RoundedArea, SdfShape, ShapePlace, SharedSceneKey, SnapshotKey,
    ThumbnailKey, UserSecond, UserShade, UserSurface,
};
use crate::elements::fold::Piece;
use crate::elements::scanout::ScanoutOps;
use crate::elements::sky::SkyLook;
use crate::output::{OutputViewSource, PresentRenderer};

/// One operation recorded by a [`RecordingRenderer`]: a frame operation, a bind or an
/// import.
///
/// Rectangles are recorded exactly as Smithay passes them: in output Physical coordinates
/// before the frame transform, except damage and opaque regions, which are relative to
/// `dst`.
#[derive(Debug, Clone, PartialEq)]
pub enum RecordedOp {
    /// `Frame::clear`.
    Clear {
        /// The clear color.
        color: Color32F,
        /// The cleared areas, in output Physical coordinates.
        at: Vec<Rectangle<i32, Physical>>,
    },
    /// `Frame::draw_solid`.
    Solid {
        /// The drawn rectangle, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
        /// The fill color.
        color: Color32F,
    },
    /// `Frame::render_texture_from_to`, with every argument.
    Texture {
        /// The drawn texture.
        texture: RecordingTexture,
        /// The sampled part of the texture, in buffer coordinates.
        src: Rectangle<f64, Buffer>,
        /// The drawn rectangle, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
        /// The opaque parts of `dst`, relative to `dst`.
        opaque_regions: Vec<Rectangle<i32, Physical>>,
        /// The transform of the texture's contents.
        src_transform: Transform,
        /// The opacity the texture is drawn with.
        alpha: f32,
    },
    /// `ColorRenderer::draw_surface_color`: `Frame::render_texture_from_to`'s arguments and
    /// the color the samples are read in.
    SurfaceColor {
        /// The drawn texture.
        texture: RecordingTexture,
        /// The sampled part of the texture, in buffer coordinates.
        src: Rectangle<f64, Buffer>,
        /// The drawn rectangle, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
        /// The opaque parts of `dst`, relative to `dst`.
        opaque_regions: Vec<Rectangle<i32, Physical>>,
        /// The transform of the texture's contents.
        src_transform: Transform,
        /// The opacity the texture is drawn with.
        alpha: f32,
        /// The decode and the adaptation of the samples.
        color: TextureColor,
    },
    /// `EffectOps::capture_backdrop`.
    CaptureBackdrop {
        /// What the capture is processed with.
        effect: BackdropEffect,
        /// The captured area, in output Physical coordinates; it may extend past the output.
        region: Rectangle<i32, Physical>,
        /// The serial of the issued capture; a renderer numbers its captures from 0.
        backdrop: u64,
    },
    /// `EffectOps::draw_backdrop`.
    DrawBackdrop {
        /// The serial of the drawn capture, as recorded by its `CaptureBackdrop`.
        backdrop: u64,
        /// The drawn rectangle, in output Physical coordinates; it may extend past the output.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_plane`.
    Plane {
        /// The drawn texture.
        texture: RecordingTexture,
        /// The sampled part of the texture, in buffer coordinates.
        src: Rectangle<f64, Buffer>,
        /// The transform of the texture's contents.
        src_transform: Transform,
        /// The plane and how it is drawn.
        effect: PlaneEffect,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_crossfade`.
    Crossfade {
        /// The old texture, its sampled part and the transform of its contents.
        old: (RecordingTexture, Rectangle<f64, Buffer>, Transform),
        /// The new texture, likewise.
        new: (RecordingTexture, Rectangle<f64, Buffer>, Transform),
        /// How far from the old to the new texture.
        t: f32,
        /// The plane and how it is drawn.
        effect: PlaneEffect,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_mesh`.
    Mesh {
        /// The drawn texture.
        texture: RecordingTexture,
        /// The sampled part of the texture, in buffer coordinates.
        src: Rectangle<f64, Buffer>,
        /// The transform of the texture's contents.
        src_transform: Transform,
        /// The surface and how it is drawn.
        effect: MeshEffect,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_user`.
    User {
        /// The window's texture.
        texture: RecordingTexture,
        /// The sampled part of the texture, in buffer coordinates.
        src: Rectangle<f64, Buffer>,
        /// The texture at binding 1, if any.
        second: Option<RecordingTexture>,
        /// The backdrop at binding 1 (its serial), if any.
        backdrop: Option<u64>,
        /// The surface.
        surface: UserSurface,
        /// The shader and its values.
        shade: UserShade,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_sdf`.
    Sdf {
        /// The shape.
        shape: SdfShape,
        /// Where it is drawn.
        place: ShapePlace,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `ScanoutOps::draw_on_scanout` (m6-plan 4.6): a shape on the output's scanout alone.
    Scanout {
        /// The shape.
        shape: SdfShape,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `ScanoutOps::draw_texture_on_scanout`.
    ScanoutTexture {
        /// The texture.
        texture: RecordingTexture,
        /// Where its top-left corner goes, in output Physical coordinates.
        at: Point<i32, Physical>,
        /// What multiplies it.
        tint: Color32F,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::glass` (m6-plan U8).
    Glass {
        /// The glass.
        glass: GlassBlur,
        /// What changed under it, absolute.
        below: Vec<Rectangle<i32, Physical>>,
        /// The serial of the issued backdrop, numbered with the captures.
        backdrop: u64,
    },
    /// `EffectOps::glass_kept` (judgment-log 134).
    GlassKept {
        /// The glass.
        glass: GlassBlur,
        /// Whether what lies under it changed since the frame that last drew it.
        changed_below: bool,
        /// The serial of the kept blur served (its `Glass`'s), if one was.
        backdrop: Option<u64>,
    },
    /// `EffectOps::draw_glass`.
    DrawGlass {
        /// The serial of the drawn blur, as recorded by its `Glass`.
        backdrop: u64,
        /// The shape.
        area: RoundedArea,
        /// Where it is drawn.
        place: ShapePlace,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_mesh_glass`.
    DrawMeshGlass {
        /// The serial of the drawn blur, as recorded by its `Glass`.
        backdrop: u64,
        /// The mask, its sampled part and the transform of its contents.
        mask: (RecordingTexture, Rectangle<f64, Buffer>, Transform),
        /// The surface and how it is drawn.
        effect: MeshEffect,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_shaded_glass`.
    DrawShadedGlass {
        /// The serial of the drawn blur, as recorded by its `Glass`.
        backdrop: u64,
        /// The mask, its sampled part and the transform of its contents.
        mask: (RecordingTexture, Rectangle<f64, Buffer>, Transform),
        /// The surface the shader draws the mask on.
        surface: UserSurface,
        /// The user's shader.
        shade: UserShade,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_fill`.
    Fill {
        /// The paint.
        paint: RecordedFill,
        /// The shape.
        area: RoundedArea,
        /// Where it is drawn.
        place: ShapePlace,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_sky`.
    Sky {
        /// The image.
        texture: RecordingTexture,
        /// How it is seen.
        look: SkyLook,
        /// The element's geometry, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
        /// The damaged parts of `dst`, relative to `dst`.
        damage: Vec<Rectangle<i32, Physical>>,
    },
    /// `EffectOps::draw_user_fill`.
    UserFill {
        /// The cache texture filled.
        target: RecordingTexture,
        /// How.
        fill: koke_render::UserFillDraw,
        /// Where binding 1 copies what is drawn so far, in output Physical coordinates.
        backdrop: Rectangle<i32, Physical>,
    },
    /// `EffectOps::begin_blend`.
    BeginBlend(BlendMode),
    /// `EffectOps::end_blend`.
    EndBlend,
    /// `EffectOps::begin_pieces`.
    BeginPieces(Vec<Piece>),
    /// `EffectOps::end_pieces`.
    EndPieces,
    /// `CursorOps::begin_cursor`: the draws up to the next [`RecordedOp::EndCursor`] are
    /// the cursor's, composited in the cursor tile.
    BeginCursor {
        /// The cursor's region, in output Physical coordinates; it may extend past the
        /// output.
        region: Rectangle<i32, Physical>,
    },
    /// `CursorOps::end_cursor`.
    EndCursor,
    /// `CursorOps::draw_pixels`: pixels in memory drawn where a cursor plane did not take them.
    CursorPixels {
        /// The pixels drawn.
        pixels: Vec<u8>,
        /// Where, in output Physical coordinates.
        dst: Rectangle<i32, Physical>,
    },
    /// `Bind::bind` of a dmabuf (recorded outside frames).
    Bind {
        /// The dmabuf's size.
        size: Size<i32, Buffer>,
        /// The dmabuf's format and modifier.
        format: Format,
    },
    /// `ImportMem::import_memory` (recorded outside frames).
    ImportMemory {
        /// The texture size.
        size: Size<i32, Buffer>,
        /// The pixel format.
        format: Fourcc,
        /// The rows are stored bottom-up.
        flipped: bool,
    },
    /// `ImportMem::update_memory` (recorded outside frames).
    UpdateMemory {
        /// The updated part of the texture.
        region: Rectangle<i32, Buffer>,
    },
    /// `ImportMemWl::import_shm_buffer` (recorded outside frames).
    ImportShm {
        /// The buffer size.
        size: Size<i32, Buffer>,
        /// The shm format.
        format: wl_shm::Format,
        /// The damage the caller passed.
        damage: Vec<Rectangle<i32, Buffer>>,
    },
    /// `ImportDma::import_dmabuf` (recorded outside frames).
    ImportDmabuf {
        /// The dmabuf's size.
        size: Size<i32, Buffer>,
        /// The dmabuf's format and modifier.
        format: Format,
        /// The damage the caller passed.
        damage: Option<Vec<Rectangle<i32, Buffer>>>,
    },
}

/// One frame started with `Renderer::render`: the frame's space and its operations.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedFrame {
    /// The `output_size` of `Renderer::render`: the mode, in the framebuffer's orientation.
    pub output_size: Size<i32, Physical>,
    /// The `dst_transform` of `Renderer::render`: the inverse of the wl_output transform.
    pub transform: Transform,
    /// The frame operations, in call order.
    pub ops: Vec<RecordedOp>,
}

/// The error of [`RecordingRenderer`]; it fails only when told to, or when an shm buffer
/// cannot be read.
#[derive(Debug, thiserror::Error)]
pub enum RecordingError {
    /// A failure requested with [`RecordingRenderer::fail_next_finish`].
    #[error("injected recording renderer failure")]
    Injected,
    /// The device was lost at this frame, as requested with
    /// [`RecordingRenderer::lose_at_finish`].
    #[error("the GPU device was lost")]
    DeviceLost,
    /// `import_shm_buffer` was given a buffer that is not a readable shm buffer.
    #[error(transparent)]
    ShmAccess(#[from] BufferAccessError),
}

/// How the fences of the frames a [`RecordingRenderer`] finishes behave.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum FenceKind {
    /// Signaled when the frame finishes, and not exportable (the default).
    #[default]
    SignaledUnexportable,
    /// Pending until [`RecordingRenderer::signal_fences`]; exports a pipe's read end, which
    /// polls readable once signaled (a sync_file stand-in). Exporting it again after the
    /// signal still returns an fd, as a `VkFence` does.
    Pipe,
    /// Pending until [`RecordingRenderer::signal_fences`]; claims to be exportable but exports
    /// nothing, as a `VkFence` whose sync_file cannot be duplicated (`EMFILE`).
    PendingExportFails,
}

/// The fence of a frame finished by [`RecordingRenderer`]: the frame's point on the
/// renderer's own timeline, and how the fence signals and exports ([`FenceKind`]). The
/// recording renderer does no GPU work; tests decide when the point completes.
#[derive(Debug)]
pub struct RecordingFence {
    /// The frame's point: 1 for the first finished frame, then consecutive.
    pub point: GpuPoint,
    signal: FenceSignal,
}

/// How a [`RecordingFence`] signals: at once, or when its renderer writes to the pipe whose
/// read end the fence holds. A dropped renderer also signals (the pipe hangs up).
#[derive(Debug)]
enum FenceSignal {
    SignaledUnexportable,
    Pipe(OwnedFd),
    PendingExportFails(OwnedFd),
}

impl FenceSignal {
    /// Whether the fence has signaled, waiting up to `timeout` for it (`None`: until it has).
    fn reached(&self, timeout: Option<&Timespec>) -> bool {
        let (Self::Pipe(read) | Self::PendingExportFails(read)) = self else {
            return true;
        };
        let mut fds = [PollFd::new(read, PollFlags::IN)];
        loop {
            match poll(&mut fds, timeout) {
                Ok(ready) => return ready > 0,
                Err(Errno::INTR) => continue,
                Err(e) => panic!("polling a recording fence's pipe failed: {e}"),
            }
        }
    }
}

impl Fence for RecordingFence {
    fn is_signaled(&self) -> bool {
        self.signal.reached(Some(&Timespec {
            tv_sec: 0,
            tv_nsec: 0,
        }))
    }

    fn wait(&self) -> Result<(), Interrupted> {
        self.signal.reached(None);
        Ok(())
    }

    fn is_exportable(&self) -> bool {
        !matches!(self.signal, FenceSignal::SignaledUnexportable)
    }

    fn export(&self) -> Option<OwnedFd> {
        match &self.signal {
            FenceSignal::Pipe(read) => Some(
                read.try_clone()
                    .expect("duplicating a recording fence's pipe fd"),
            ),
            FenceSignal::SignaledUnexportable | FenceSignal::PendingExportFails(_) => None,
        }
    }
}

/// A renderer that records the operations of each frame instead of drawing.
#[derive(Debug)]
pub struct RecordingRenderer {
    context_id: ContextId<RecordingTexture>,
    debug_flags: DebugFlags,
    frames: Vec<RecordedFrame>,
    resource_ops: Vec<RecordedOp>,
    formats: FormatSet,
    last_point: u64,
    next_texture: u64,
    backdrops: Backdrops,
    fail_next_finish: bool,
    /// Whether `ImportMem::import_memory` fails.
    fail_imports: bool,
    fence_kind: FenceKind,
    /// The write ends of the pipes of the pending fences issued so far.
    unsignaled: Vec<OwnedFd>,
    /// The device the frames are submitted to, if any.
    gpu: Option<FakeGpu>,
    /// How many more frames finish before the one that loses the device.
    lose_after: Option<u64>,
    /// The snapshots it resolves ([`RecordingRenderer::add_snapshot`]).
    snapshots: Vec<(SnapshotKey, RecordingTexture)>,
    /// The thumbnails it resolves ([`RecordingRenderer::add_thumbnail`]).
    thumbnails: Vec<(ThumbnailKey, RecordingTexture)>,
    /// The scenes it shares ([`RecordingRenderer::add_shared_scene`]).
    shared_scenes: Vec<(SharedSceneKey, RecordingTexture)>,
    /// The captures its views were given to carry and did not answer yet, once it keeps them
    /// ([`RecordingRenderer::keep_captures`]); `None`: it drops them.
    riding: Option<Vec<crate::output::capture::CaptureEncode>>,
}

impl RecordingRenderer {
    /// Creates a renderer with no recorded frames and its own texture context.
    pub fn new() -> Self {
        Self {
            gpu: None,
            lose_after: None,
            context_id: ContextId::new(),
            debug_flags: DebugFlags::empty(),
            frames: Vec::new(),
            resource_ops: Vec::new(),
            formats: FormatSet::default(),
            last_point: 0,
            next_texture: 0,
            backdrops: Backdrops::default(),
            fail_next_finish: false,
            fail_imports: false,
            fence_kind: FenceKind::default(),
            unsignaled: Vec::new(),
            snapshots: Vec::new(),
            thumbnails: Vec::new(),
            shared_scenes: Vec::new(),
            riding: None,
        }
    }

    /// A renderer of the device `gpu` (a generation of it): its frames take the points
    /// after the device's last one, and are submitted to it.
    pub fn on_gpu(gpu: FakeGpu) -> Self {
        Self {
            last_point: gpu.last_submitted().get(),
            gpu: Some(gpu),
            ..Self::new()
        }
    }

    /// Makes the `n`th `Frame::finish` from now (1: the next) fail with
    /// [`RecordingError::DeviceLost`] and lose the renderer's [`FakeGpu`], if it has one.
    ///
    /// # Panics
    /// If `n` is 0.
    pub fn lose_at_finish(&mut self, n: u64) {
        assert!(n > 0, "the first frame from now is 1");
        self.lose_after = Some(n - 1);
    }

    /// Makes `Frame::finish` of the next started frame fail with [`RecordingError::Injected`].
    ///
    /// The frame still records its operations; frames after it finish normally.
    pub fn fail_next_finish(&mut self) {
        self.fail_next_finish = true;
    }

    /// Whether the imports of pixels in memory fail from now on, with
    /// [`RecordingError::Injected`].
    pub fn fail_imports(&mut self, fail: bool) {
        self.fail_imports = fail;
    }

    /// The fences of the frames finished from now on are of `kind`.
    pub fn set_fence_kind(&mut self, kind: FenceKind) {
        self.fence_kind = kind;
    }

    /// From now on the captures its views are given to carry are kept: no frame draws them,
    /// the view's `capture_rest` answers each `Unchanged`, and its `abandon_rest` drops them
    /// unanswered (by default every capture given is dropped unanswered).
    pub(crate) fn keep_captures(&mut self) {
        self.riding.get_or_insert_with(Vec::new);
    }

    /// Signals every pending fence issued so far.
    pub fn signal_fences(&mut self) {
        for write in self.unsignaled.drain(..) {
            rustix::io::write(&write, b"s").expect("signalling a recording fence's pipe");
        }
    }

    /// Every frame started so far, one entry per `Renderer::render` call.
    pub fn frames(&self) -> &[RecordedFrame] {
        &self.frames
    }

    /// The binds and imports so far, in call order.
    pub fn resource_ops(&self) -> &[RecordedOp] {
        &self.resource_ops
    }

    /// Sets the formats reported by `Bind::supported_formats` and
    /// `ImportDma::dmabuf_formats` (none until set). Binds and imports accept any format.
    pub fn set_supported_formats(&mut self, formats: FormatSet) {
        self.formats = formats;
    }

    /// Returns the recorded frames and forgets them.
    pub fn take_frames(&mut self) -> Vec<RecordedFrame> {
        std::mem::take(&mut self.frames)
    }

    /// Resolves snapshot `key` (a ghost's, a crossfade's image) from now on to a new texture of
    /// `size`, which it returns: what a scene that names it draws, as the real renderer's
    /// snapshot of that size would.
    #[cfg(test)]
    pub(crate) fn add_snapshot(
        &mut self,
        key: SnapshotKey,
        size: Size<i32, Buffer>,
    ) -> RecordingTexture {
        let texture = self.issue_texture(size, Some(Fourcc::Argb8888), false);
        self.snapshots.push((key, texture.clone()));
        texture
    }

    /// Resolves thumbnail `key` (an overview's image of a window) from now on to a new
    /// texture of `size`, which it returns, as the real renderer's thumbnail would.
    #[cfg(test)]
    pub(crate) fn add_thumbnail(
        &mut self,
        key: ThumbnailKey,
        size: Size<i32, Buffer>,
    ) -> RecordingTexture {
        let texture = self.issue_texture(size, Some(Fourcc::Argb8888), false);
        self.thumbnails.push((key, texture.clone()));
        texture
    }

    /// Shares a scene of `size` under `key` from now on, whose new texture it returns.
    #[cfg(test)]
    pub(crate) fn add_shared_scene(
        &mut self,
        key: SharedSceneKey,
        size: Size<i32, Buffer>,
    ) -> RecordingTexture {
        let texture = self.issue_texture(size, Some(Fourcc::Abgr16161616f), false);
        self.shared_scenes.push((key, texture.clone()));
        texture
    }

    /// A new texture; textures are numbered from 0 in import order.
    fn issue_texture(
        &mut self,
        size: Size<i32, Buffer>,
        format: Option<Fourcc>,
        y_invert: bool,
    ) -> RecordingTexture {
        let texture = RecordingTexture {
            id: self.next_texture,
            size,
            format,
            y_invert,
        };
        self.next_texture += 1;
        texture
    }

    /// The number of captured backdrop handles that are still held somewhere.
    pub fn live_backdrops(&self) -> usize {
        Rc::strong_count(&self.backdrops.token) - 1
    }

    /// The backdrops from the next frame on are a new table's, as an output's whose scene was
    /// replaced or whose device was rebuilt: the frames hold none issued before
    /// ([`EffectOps::holds`]), and it keeps no blur and no stale glass of the old. Their
    /// serials go on.
    #[cfg(test)]
    pub(crate) fn new_backdrop_table(&mut self) {
        self.backdrops.table += 1;
        self.backdrops.kept.clear();
        self.backdrops.stale.clear();
    }

    /// The backdrops let the kept blur of `glass` go, unmarked, as koke-render's content cache
    /// does to make room (past its size, `GlassCache::computed`'s least recently drawn; or
    /// past its images' bytes, `GlassCache::forget_unheld`): its next `EffectOps::glass_kept`
    /// finds none (and marks it then).
    #[cfg(test)]
    pub(crate) fn forget_kept(&mut self, glass: u64) {
        self.backdrops.kept.remove(&glass);
    }

    /// The stale glasses (by glass id) with how often each was marked since its last
    /// `EffectOps::glass`, as koke-render's `Backdrops::stale_glasses` tells an output's.
    #[cfg(test)]
    pub(crate) fn stale_glasses(&self) -> Vec<(u64, u64)> {
        self.backdrops
            .stale
            .iter()
            .map(|(id, marks)| (*id, *marks))
            .collect()
    }

    /// The generation of its backdrops' table, as koke-render's `Backdrops::generation`
    /// tells an output's ([`Self::new_backdrop_table`] moves it on).
    #[cfg(test)]
    pub(crate) fn backdrop_table(&self) -> u64 {
        self.backdrops.table
    }
}

impl Default for RecordingRenderer {
    fn default() -> Self {
        Self::new()
    }
}

/// Issues backdrop handles of its current table and tracks how many of them are alive. As
/// koke-render's content cache (judgment-log 134), it keeps each glass's last blur (its
/// `EffectOps::glass` call's blur and backdrop serial, never a handle) for
/// `EffectOps::glass_kept`, and the stale glasses with how often each was marked.
#[derive(Debug, Default)]
struct Backdrops {
    next: u64,
    table: u64,
    token: Rc<()>,
    kept: std::collections::BTreeMap<u64, (GlassBlur, u64)>,
    stale: std::collections::BTreeMap<u64, u64>,
}

impl Backdrops {
    fn issue(&mut self) -> RecordingBackdrop {
        let backdrop = RecordingBackdrop {
            serial: self.next,
            table: self.table,
            _alive: Rc::clone(&self.token),
        };
        self.next += 1;
        backdrop
    }

    /// `glass` was blurred anew into the backdrop of `serial`: kept, no longer stale.
    fn blurred(&mut self, glass: &GlassBlur, serial: u64) {
        self.kept.insert(glass.id, (*glass, serial));
        self.stale.remove(&glass.id);
    }

    /// The kept blur of `glass` (one of the same blur, region and blur epoch), as a new
    /// handle of the serial it was issued under; `glass` is marked stale if `changed_below`
    /// or if it has none.
    fn kept(&mut self, glass: &GlassBlur, changed_below: bool) -> Option<RecordingBackdrop> {
        let serial = self
            .kept
            .get(&glass.id)
            .filter(|(blur, _)| blur == glass)
            .map(|(_, serial)| *serial);
        if changed_below || serial.is_none() {
            *self.stale.entry(glass.id).or_default() += 1;
        }
        serial.map(|serial| RecordingBackdrop {
            serial,
            table: self.table,
            _alive: Rc::clone(&self.token),
        })
    }
}

/// A fill's paint as `EffectOps::draw_fill` was given it ([`RecordedOp::Fill`]).
#[derive(Debug, Clone, PartialEq)]
pub enum RecordedFill {
    /// A gradient.
    Gradient(GradientFill),
    /// An image: its texture, sampled rectangle and contents' transform, where one copy
    /// lies and in what units, whether it repeats and lies over black, and its tint.
    Image {
        texture: RecordingTexture,
        src: Rectangle<f64, Buffer>,
        transform: Transform,
        copy: koke_geom::Rect<f64, koke_geom::OutputPhysical>,
        anchor: koke_render::ops::ImageAnchor,
        tile: bool,
        over_black: bool,
        tint: [f32; 4],
    },
}

/// The backdrop handle of [`RecordingRenderer`].
#[derive(Debug, Clone)]
pub(crate) struct RecordingBackdrop {
    serial: u64,
    table: u64,
    _alive: Rc<()>,
}

/// The texture type of [`RecordingRenderer`]: what an import describes, and no pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingTexture {
    id: u64,
    size: Size<i32, Buffer>,
    format: Option<Fourcc>,
    y_invert: bool,
}

impl RecordingTexture {
    /// The texture's number: its renderer numbers textures from 0 in import order.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// The size in buffer pixels.
    pub fn size(&self) -> Size<i32, Buffer> {
        self.size
    }

    /// True if the rows are stored bottom-up (a flipped memory import or a Y_INVERT
    /// dmabuf).
    pub fn y_invert(&self) -> bool {
        self.y_invert
    }
}

impl Texture for RecordingTexture {
    fn width(&self) -> u32 {
        self.size.w.unsigned_abs()
    }

    fn height(&self) -> u32 {
        self.size.h.unsigned_abs()
    }

    /// The imported format; `None` for an shm format without a fourcc.
    fn format(&self) -> Option<Fourcc> {
        self.format
    }
}

/// The framebuffer type of [`RecordingRenderer`]; it has a size and no pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordingFramebuffer {
    size: Size<i32, Buffer>,
}

impl RecordingFramebuffer {
    /// Creates a framebuffer of `size` buffer pixels.
    pub fn new(size: Size<i32, Buffer>) -> Self {
        Self { size }
    }
}

impl Texture for RecordingFramebuffer {
    fn width(&self) -> u32 {
        self.size.w.unsigned_abs()
    }

    fn height(&self) -> u32 {
        self.size.h.unsigned_abs()
    }

    fn format(&self) -> Option<Fourcc> {
        None
    }
}

/// An in-progress frame of [`RecordingRenderer`]. It appends to the renderer's log.
#[derive(Debug)]
pub struct RecordingFrame<'frame> {
    frame: &'frame mut RecordedFrame,
    backdrops: &'frame mut Backdrops,
    last_point: &'frame mut u64,
    context_id: ContextId<RecordingTexture>,
    fail_finish: bool,
    fence_kind: FenceKind,
    unsignaled: &'frame mut Vec<OwnedFd>,
    gpu: Option<&'frame FakeGpu>,
    lose_after: &'frame mut Option<u64>,
}

impl Frame for RecordingFrame<'_> {
    type Error = RecordingError;
    type TextureId = RecordingTexture;

    fn context_id(&self) -> ContextId<RecordingTexture> {
        self.context_id.clone()
    }

    fn clear(
        &mut self,
        color: Color32F,
        at: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.ops.push(RecordedOp::Clear {
            color,
            at: at.to_vec(),
        });
        Ok(())
    }

    fn draw_solid(
        &mut self,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        color: Color32F,
    ) -> Result<(), RecordingError> {
        self.frame.ops.push(RecordedOp::Solid {
            dst,
            damage: damage.to_vec(),
            color,
        });
        Ok(())
    }

    fn render_texture_from_to(
        &mut self,
        texture: &RecordingTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
    ) -> Result<(), RecordingError> {
        self.frame.ops.push(RecordedOp::Texture {
            texture: texture.clone(),
            src,
            dst,
            damage: damage.to_vec(),
            opaque_regions: opaque_regions.to_vec(),
            src_transform,
            alpha,
        });
        Ok(())
    }

    fn transformation(&self) -> Transform {
        self.frame.transform
    }

    fn output_size(&self) -> Size<i32, Physical> {
        self.frame.output_size
    }

    fn wait(&mut self, _sync: &SyncPoint) -> Result<(), RecordingError> {
        Ok(())
    }

    fn finish(self) -> Result<SyncPoint, RecordingError> {
        match *self.lose_after {
            Some(0) => {
                *self.lose_after = None;
                if let Some(gpu) = self.gpu {
                    gpu.lose();
                }
                return Err(RecordingError::DeviceLost);
            }
            Some(n) => *self.lose_after = Some(n - 1),
            None => {}
        }
        if self.fail_finish {
            return Err(RecordingError::Injected);
        }
        *self.last_point += 1;
        if let Some(gpu) = self.gpu {
            gpu.submit(GpuPoint::new(*self.last_point));
        }
        let mut pending = || {
            let (read, write) = rustix::pipe::pipe().expect("a pipe for a recording fence");
            self.unsignaled.push(write);
            read
        };
        let signal = match self.fence_kind {
            FenceKind::SignaledUnexportable => FenceSignal::SignaledUnexportable,
            FenceKind::Pipe => FenceSignal::Pipe(pending()),
            FenceKind::PendingExportFails => FenceSignal::PendingExportFails(pending()),
        };
        Ok(SyncPoint::from(RecordingFence {
            point: GpuPoint::new(*self.last_point),
            signal,
        }))
    }
}

impl RendererSuper for RecordingRenderer {
    type Error = RecordingError;
    type TextureId = RecordingTexture;
    type Framebuffer<'buffer> = RecordingFramebuffer;
    type Frame<'frame, 'buffer>
        = RecordingFrame<'frame>
    where
        'buffer: 'frame,
        Self: 'frame;
}

impl Renderer for RecordingRenderer {
    fn context_id(&self) -> ContextId<RecordingTexture> {
        self.context_id.clone()
    }

    fn downscale_filter(&mut self, _filter: TextureFilter) -> Result<(), RecordingError> {
        Ok(())
    }

    fn upscale_filter(&mut self, _filter: TextureFilter) -> Result<(), RecordingError> {
        Ok(())
    }

    fn set_debug_flags(&mut self, flags: DebugFlags) {
        self.debug_flags = flags;
    }

    fn debug_flags(&self) -> DebugFlags {
        self.debug_flags
    }

    fn render<'frame, 'buffer>(
        &'frame mut self,
        _framebuffer: &'frame mut RecordingFramebuffer,
        output_size: Size<i32, Physical>,
        dst_transform: Transform,
    ) -> Result<RecordingFrame<'frame>, RecordingError>
    where
        'buffer: 'frame,
    {
        let index = self.frames.len();
        self.frames.push(RecordedFrame {
            output_size,
            transform: dst_transform,
            ops: Vec::new(),
        });
        Ok(RecordingFrame {
            frame: &mut self.frames[index],
            backdrops: &mut self.backdrops,
            last_point: &mut self.last_point,
            context_id: self.context_id.clone(),
            fail_finish: std::mem::take(&mut self.fail_next_finish),
            fence_kind: self.fence_kind,
            unsignaled: &mut self.unsignaled,
            gpu: self.gpu.as_ref(),
            lose_after: &mut self.lose_after,
        })
    }

    fn wait(&mut self, _sync: &SyncPoint) -> Result<(), RecordingError> {
        Ok(())
    }
}

impl Bind<Dmabuf> for RecordingRenderer {
    fn bind(&mut self, target: &mut Dmabuf) -> Result<RecordingFramebuffer, RecordingError> {
        self.resource_ops.push(RecordedOp::Bind {
            size: target.size(),
            format: target.format(),
        });
        Ok(RecordingFramebuffer::new(target.size()))
    }

    fn supported_formats(&self) -> Option<FormatSet> {
        Some(self.formats.clone())
    }
}

impl ImportMem for RecordingRenderer {
    fn import_memory(
        &mut self,
        _data: &[u8],
        format: Fourcc,
        size: Size<i32, Buffer>,
        flipped: bool,
    ) -> Result<RecordingTexture, RecordingError> {
        if self.fail_imports {
            return Err(RecordingError::Injected);
        }
        self.resource_ops.push(RecordedOp::ImportMemory {
            size,
            format,
            flipped,
        });
        Ok(self.issue_texture(size, Some(format), flipped))
    }

    fn update_memory(
        &mut self,
        _texture: &RecordingTexture,
        _data: &[u8],
        region: Rectangle<i32, Buffer>,
    ) -> Result<(), RecordingError> {
        self.resource_ops.push(RecordedOp::UpdateMemory { region });
        Ok(())
    }

    fn mem_formats(&self) -> Box<dyn Iterator<Item = Fourcc>> {
        Box::new(
            [
                Fourcc::Argb8888,
                Fourcc::Xrgb8888,
                Fourcc::Abgr8888,
                Fourcc::Xbgr8888,
            ]
            .into_iter(),
        )
    }
}

impl ImportMemWl for RecordingRenderer {
    fn import_shm_buffer(
        &mut self,
        buffer: &WlBuffer,
        _surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, Buffer>],
    ) -> Result<RecordingTexture, RecordingError> {
        let (size, format) = with_buffer_contents(buffer, |_, _, data| {
            (Size::from((data.width, data.height)), data.format)
        })?;
        self.resource_ops.push(RecordedOp::ImportShm {
            size,
            format,
            damage: damage.to_vec(),
        });
        Ok(self.issue_texture(size, shm_format_to_fourcc(format), false))
    }
}

impl ImportDma for RecordingRenderer {
    fn dmabuf_formats(&self) -> FormatSet {
        self.formats.clone()
    }

    fn import_dmabuf(
        &mut self,
        dmabuf: &Dmabuf,
        damage: Option<&[Rectangle<i32, Buffer>]>,
    ) -> Result<RecordingTexture, RecordingError> {
        self.resource_ops.push(RecordedOp::ImportDmabuf {
            size: dmabuf.size(),
            format: dmabuf.format(),
            damage: damage.map(<[_]>::to_vec),
        });
        Ok(self.issue_texture(
            dmabuf.size(),
            Some(dmabuf.format().code),
            dmabuf.y_inverted(),
        ))
    }
}

impl ImportDmaWl for RecordingRenderer {}

impl PresentRenderer for RecordingRenderer {
    fn completion_point(sync: &SyncPoint) -> Option<GpuPoint> {
        sync.get::<RecordingFence>().map(|f| f.point)
    }
}

impl OutputViewSource<FakeOutputScene> for RecordingRenderer {
    type Tex = RecordingTexture;
    type Err = RecordingError;
    type View<'a> = RecordingOutputRenderer<'a>;

    fn view<'a>(&'a mut self, _scene: &'a mut FakeOutputScene) -> RecordingOutputRenderer<'a> {
        RecordingOutputRenderer::new(self)
    }
}

/// The effect and cursor operations of a [`RecordingFrame`].
#[derive(Debug)]
pub(crate) struct RecordingEffects<'a, 'frame> {
    frame: &'a mut RecordingFrame<'frame>,
}

impl EffectOps for RecordingEffects<'_, '_> {
    type Error = RecordingError;
    type Backdrop = RecordingBackdrop;
    type Texture = RecordingTexture;

    fn draw_plane(
        &mut self,
        texture: PlaneTexture<'_, RecordingTexture>,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::Plane {
            texture: texture.texture.clone(),
            src: texture.src,
            src_transform: texture.transform,
            effect: *effect,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_crossfade(
        &mut self,
        old: PlaneTexture<'_, RecordingTexture>,
        new: PlaneTexture<'_, RecordingTexture>,
        t: f32,
        effect: &PlaneEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        let recorded =
            |p: PlaneTexture<'_, RecordingTexture>| (p.texture.clone(), p.src, p.transform);
        self.frame.frame.ops.push(RecordedOp::Crossfade {
            old: recorded(old),
            new: recorded(new),
            t,
            effect: *effect,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_mesh(
        &mut self,
        texture: PlaneTexture<'_, RecordingTexture>,
        effect: &MeshEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::Mesh {
            texture: texture.texture.clone(),
            src: texture.src,
            src_transform: texture.transform,
            effect: *effect,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_user(
        &mut self,
        texture: PlaneTexture<'_, RecordingTexture>,
        second: UserSecond<'_, RecordingTexture, RecordingBackdrop>,
        surface: &UserSurface,
        shade: &UserShade,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        let (second, backdrop) = match second {
            UserSecond::Clear => (None, None),
            UserSecond::Texture(t) => (Some(t.texture.clone()), None),
            UserSecond::Backdrop(b) => (None, Some(b.serial)),
        };
        self.frame.frame.ops.push(RecordedOp::User {
            texture: texture.texture.clone(),
            src: texture.src,
            second,
            backdrop,
            surface: *surface,
            shade: *shade,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_sdf(
        &mut self,
        shape: &SdfShape,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::Sdf {
            shape: *shape,
            place: *place,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn capture_backdrop(
        &mut self,
        region: Rectangle<i32, Physical>,
        effect: BackdropEffect,
    ) -> Result<RecordingBackdrop, RecordingError> {
        let backdrop = self.frame.backdrops.issue();
        self.frame.frame.ops.push(RecordedOp::CaptureBackdrop {
            effect,
            region,
            backdrop: backdrop.serial,
        });
        Ok(backdrop)
    }

    fn draw_backdrop(
        &mut self,
        backdrop: &RecordingBackdrop,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::DrawBackdrop {
            backdrop: backdrop.serial,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn glass(
        &mut self,
        glass: &GlassBlur,
        below: &[Rectangle<i32, Physical>],
    ) -> Result<RecordingBackdrop, RecordingError> {
        let backdrop = self.frame.backdrops.issue();
        self.frame.backdrops.blurred(glass, backdrop.serial);
        self.frame.frame.ops.push(RecordedOp::Glass {
            glass: *glass,
            below: below.to_vec(),
            backdrop: backdrop.serial,
        });
        Ok(backdrop)
    }

    fn glass_kept(
        &mut self,
        glass: &GlassBlur,
        changed_below: bool,
    ) -> Result<Option<RecordingBackdrop>, RecordingError> {
        let backdrop = self.frame.backdrops.kept(glass, changed_below);
        self.frame.frame.ops.push(RecordedOp::GlassKept {
            glass: *glass,
            changed_below,
            backdrop: backdrop.as_ref().map(|b| b.serial),
        });
        Ok(backdrop)
    }

    fn holds(&self, backdrop: &RecordingBackdrop) -> bool {
        backdrop.table == self.frame.backdrops.table
    }

    fn draw_glass(
        &mut self,
        backdrop: &RecordingBackdrop,
        area: &RoundedArea,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::DrawGlass {
            backdrop: backdrop.serial,
            area: *area,
            place: *place,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_mesh_glass(
        &mut self,
        backdrop: &RecordingBackdrop,
        mask: PlaneTexture<'_, RecordingTexture>,
        effect: &MeshEffect,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::DrawMeshGlass {
            backdrop: backdrop.serial,
            mask: (mask.texture.clone(), mask.src, mask.transform),
            effect: *effect,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_shaded_glass(
        &mut self,
        backdrop: &RecordingBackdrop,
        mask: PlaneTexture<'_, RecordingTexture>,
        surface: &UserSurface,
        shade: &UserShade,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::DrawShadedGlass {
            backdrop: backdrop.serial,
            mask: (mask.texture.clone(), mask.src, mask.transform),
            surface: *surface,
            shade: *shade,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_fill(
        &mut self,
        paint: FillPaint<'_, RecordingTexture>,
        area: &RoundedArea,
        place: &ShapePlace,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        let paint = match paint {
            FillPaint::Gradient(g) => RecordedFill::Gradient(g.clone()),
            FillPaint::Image(image) => RecordedFill::Image {
                texture: image.texture.texture.clone(),
                src: image.texture.src,
                transform: image.texture.transform,
                copy: image.copy,
                anchor: image.anchor,
                tile: image.tile,
                over_black: image.over_black,
                tint: image.tint,
            },
        };
        self.frame.frame.ops.push(RecordedOp::Fill {
            paint,
            area: *area,
            place: *place,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_sky(
        &mut self,
        texture: &RecordingTexture,
        look: &SkyLook,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::Sky {
            texture: texture.clone(),
            look: *look,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_user_fill(
        &mut self,
        target: &RecordingTexture,
        fill: &koke_render::UserFillDraw,
        backdrop: Rectangle<i32, Physical>,
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::UserFill {
            target: target.clone(),
            fill: *fill,
            backdrop,
        });
        Ok(())
    }

    fn begin_blend(&mut self, blend: BlendMode) {
        self.frame.frame.ops.push(RecordedOp::BeginBlend(blend));
    }

    fn end_blend(&mut self) {
        self.frame.frame.ops.push(RecordedOp::EndBlend);
    }

    fn begin_pieces(&mut self, pieces: &[Piece]) {
        let pieces = pieces.to_vec();
        self.frame.frame.ops.push(RecordedOp::BeginPieces(pieces));
    }

    fn end_pieces(&mut self) {
        self.frame.frame.ops.push(RecordedOp::EndPieces);
    }
}

impl ScanoutOps for RecordingEffects<'_, '_> {
    type Error = RecordingError;
    type Texture = RecordingTexture;

    fn draw_texture_on_scanout(
        &mut self,
        texture: &RecordingTexture,
        at: Point<i32, Physical>,
        tint: Color32F,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::ScanoutTexture {
            texture: texture.clone(),
            at,
            tint,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }

    fn draw_on_scanout(
        &mut self,
        shape: &SdfShape,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
    ) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::Scanout {
            shape: *shape,
            dst,
            damage: damage.to_vec(),
        });
        Ok(())
    }
}

impl CursorOps for RecordingEffects<'_, '_> {
    type Error = RecordingError;

    fn begin_cursor(&mut self, region: Rectangle<i32, Physical>) -> Result<(), RecordingError> {
        self.frame
            .frame
            .ops
            .push(RecordedOp::BeginCursor { region });
        Ok(())
    }

    fn end_cursor(&mut self) -> Result<(), RecordingError> {
        self.frame.frame.ops.push(RecordedOp::EndCursor);
        Ok(())
    }

    fn draw_pixels(
        &mut self,
        pixels: &MemoryBuffer,
        at: Point<i32, Physical>,
    ) -> Result<(), RecordingError> {
        let size = pixels.size();
        self.frame.frame.ops.push(RecordedOp::CursorPixels {
            pixels: pixels.to_vec(),
            dst: Rectangle::new(at, (size.w, size.h).into()),
        });
        Ok(())
    }
}

impl RecordingFrame<'_> {
    /// Records a texture drawn in `color`.
    #[expect(
        clippy::too_many_arguments,
        reason = "Frame::render_texture_from_to's arguments and the color"
    )]
    fn record_in_color(
        &mut self,
        texture: &RecordingTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        color: TextureColor,
    ) {
        self.frame.ops.push(RecordedOp::SurfaceColor {
            texture: texture.clone(),
            src,
            dst,
            damage: damage.to_vec(),
            opaque_regions: opaque_regions.to_vec(),
            src_transform,
            alpha,
            color,
        });
    }
}

impl ColorRenderer for RecordingRenderer {
    fn draw_surface_color<'f, 'b>(
        frame: &mut RecordingFrame<'f>,
        texture: &RecordingTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        color: TextureColor,
    ) -> Result<(), RecordingError>
    where
        'b: 'f,
    {
        frame.record_in_color(
            texture,
            src,
            dst,
            damage,
            opaque_regions,
            src_transform,
            alpha,
            color,
        );
        Ok(())
    }
}

impl EffectRenderer for RecordingRenderer {
    type Backdrop = RecordingBackdrop;
    type Ops<'a, 'f, 'b>
        = RecordingEffects<'a, 'f>
    where
        Self: 'f,
        'b: 'f,
        'f: 'a;

    fn effects<'a, 'f, 'b>(frame: &'a mut RecordingFrame<'f>) -> RecordingEffects<'a, 'f>
    where
        'b: 'f,
    {
        RecordingEffects { frame }
    }

    fn snapshot_texture(&self, key: SnapshotKey) -> Option<RecordingTexture> {
        self.snapshots
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, texture)| texture.clone())
    }

    fn thumbnail_texture(&self, key: ThumbnailKey) -> Option<RecordingTexture> {
        self.thumbnails
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, texture)| texture.clone())
    }

    fn shared_scene_texture(&self, key: SharedSceneKey) -> Option<RecordingTexture> {
        self.shared_scenes
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, texture)| texture.clone())
    }
}

/// A per-output view of a [`RecordingRenderer`], shaped like the output-scoped renderer
/// that a real backend hands to Smithay for one output.
#[derive(Debug)]
pub struct RecordingOutputRenderer<'r> {
    renderer: &'r mut RecordingRenderer,
}

impl<'r> RecordingOutputRenderer<'r> {
    /// Wraps `renderer`; frames rendered through the view are recorded in `renderer`.
    pub fn new(renderer: &'r mut RecordingRenderer) -> Self {
        Self { renderer }
    }
}

impl RendererSuper for RecordingOutputRenderer<'_> {
    type Error = RecordingError;
    type TextureId = RecordingTexture;
    type Framebuffer<'buffer> = RecordingFramebuffer;
    type Frame<'frame, 'buffer>
        = RecordingFrame<'frame>
    where
        'buffer: 'frame,
        Self: 'frame;
}

impl Renderer for RecordingOutputRenderer<'_> {
    fn context_id(&self) -> ContextId<RecordingTexture> {
        self.renderer.context_id()
    }

    fn downscale_filter(&mut self, filter: TextureFilter) -> Result<(), RecordingError> {
        self.renderer.downscale_filter(filter)
    }

    fn upscale_filter(&mut self, filter: TextureFilter) -> Result<(), RecordingError> {
        self.renderer.upscale_filter(filter)
    }

    fn set_debug_flags(&mut self, flags: DebugFlags) {
        self.renderer.set_debug_flags(flags);
    }

    fn debug_flags(&self) -> DebugFlags {
        self.renderer.debug_flags()
    }

    fn render<'frame, 'buffer>(
        &'frame mut self,
        framebuffer: &'frame mut RecordingFramebuffer,
        output_size: Size<i32, Physical>,
        dst_transform: Transform,
    ) -> Result<RecordingFrame<'frame>, RecordingError>
    where
        'buffer: 'frame,
    {
        self.renderer
            .render(framebuffer, output_size, dst_transform)
    }

    fn wait(&mut self, sync: &SyncPoint) -> Result<(), RecordingError> {
        self.renderer.wait(sync)
    }
}

impl Bind<Dmabuf> for RecordingOutputRenderer<'_> {
    fn bind(&mut self, target: &mut Dmabuf) -> Result<RecordingFramebuffer, RecordingError> {
        self.renderer.bind(target)
    }

    fn supported_formats(&self) -> Option<FormatSet> {
        self.renderer.supported_formats()
    }
}

impl ImportMem for RecordingOutputRenderer<'_> {
    fn import_memory(
        &mut self,
        data: &[u8],
        format: Fourcc,
        size: Size<i32, Buffer>,
        flipped: bool,
    ) -> Result<RecordingTexture, RecordingError> {
        self.renderer.import_memory(data, format, size, flipped)
    }

    fn update_memory(
        &mut self,
        texture: &RecordingTexture,
        data: &[u8],
        region: Rectangle<i32, Buffer>,
    ) -> Result<(), RecordingError> {
        self.renderer.update_memory(texture, data, region)
    }

    fn mem_formats(&self) -> Box<dyn Iterator<Item = Fourcc>> {
        self.renderer.mem_formats()
    }
}

impl ImportMemWl for RecordingOutputRenderer<'_> {
    fn import_shm_buffer(
        &mut self,
        buffer: &WlBuffer,
        surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, Buffer>],
    ) -> Result<RecordingTexture, RecordingError> {
        self.renderer.import_shm_buffer(buffer, surface, damage)
    }
}

impl ImportDma for RecordingOutputRenderer<'_> {
    fn dmabuf_formats(&self) -> FormatSet {
        self.renderer.dmabuf_formats()
    }

    fn import_dmabuf(
        &mut self,
        dmabuf: &Dmabuf,
        damage: Option<&[Rectangle<i32, Buffer>]>,
    ) -> Result<RecordingTexture, RecordingError> {
        self.renderer.import_dmabuf(dmabuf, damage)
    }
}

impl ImportDmaWl for RecordingOutputRenderer<'_> {}

/// Post-processes nothing: the recording keeps the frame's elements only.
impl crate::output::view::PostView for RecordingOutputRenderer<'_> {
    fn post_process(&mut self, _warp: Option<koke_render::Warp>) {}
}

/// Draws no user's shader: the recording runs no budget.
impl crate::output::view::UserDrawView for RecordingOutputRenderer<'_> {
    fn take_user_drawn(&mut self) -> Vec<koke_render::UserDrawKey> {
        Vec::new()
    }
}

/// Draws no capture: every capture given is dropped unanswered, or, once the renderer keeps
/// them ([`RecordingRenderer::keep_captures`]), answered `Unchanged` by `capture_rest` and
/// dropped by `abandon_rest`.
impl crate::output::capture::CaptureView for RecordingOutputRenderer<'_> {
    type Error = RecordingError;

    fn show_cursor(&mut self, _region: Option<Rectangle<i32, Physical>>) {}

    fn ride(&mut self, captures: Vec<crate::output::capture::CaptureEncode>) {
        match &mut self.renderer.riding {
            Some(riding) => riding.extend(captures),
            None => drop(captures),
        }
    }

    fn capture_rest(&mut self) -> Result<Option<GpuPoint>, RecordingError> {
        if let Some(riding) = &mut self.renderer.riding {
            for capture in riding.drain(..) {
                capture
                    .ticket
                    .fulfil(crate::output::capture::CaptureOutcome::Unchanged);
            }
        }
        Ok(None)
    }

    fn abandon_rest(&mut self) {
        if let Some(riding) = &mut self.renderer.riding {
            riding.clear();
        }
    }
}

impl PresentRenderer for RecordingOutputRenderer<'_> {
    fn completion_point(sync: &SyncPoint) -> Option<GpuPoint> {
        RecordingRenderer::completion_point(sync)
    }
}

impl ColorRenderer for RecordingOutputRenderer<'_> {
    fn draw_surface_color<'f, 'b>(
        frame: &mut RecordingFrame<'f>,
        texture: &RecordingTexture,
        src: Rectangle<f64, Buffer>,
        dst: Rectangle<i32, Physical>,
        damage: &[Rectangle<i32, Physical>],
        opaque_regions: &[Rectangle<i32, Physical>],
        src_transform: Transform,
        alpha: f32,
        color: TextureColor,
    ) -> Result<(), RecordingError>
    where
        'b: 'f,
    {
        RecordingRenderer::draw_surface_color(
            frame,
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

impl EffectRenderer for RecordingOutputRenderer<'_> {
    type Backdrop = RecordingBackdrop;
    type Ops<'a, 'f, 'b>
        = RecordingEffects<'a, 'f>
    where
        Self: 'f,
        'b: 'f,
        'f: 'a;

    fn effects<'a, 'f, 'b>(frame: &'a mut RecordingFrame<'f>) -> RecordingEffects<'a, 'f>
    where
        'b: 'f,
    {
        RecordingEffects { frame }
    }

    fn snapshot_texture(&self, key: SnapshotKey) -> Option<RecordingTexture> {
        self.renderer.snapshot_texture(key)
    }

    fn thumbnail_texture(&self, key: ThumbnailKey) -> Option<RecordingTexture> {
        self.renderer.thumbnail_texture(key)
    }

    fn shared_scene_texture(&self, key: SharedSceneKey) -> Option<RecordingTexture> {
        self.renderer.shared_scene_texture(key)
    }
}

#[cfg(test)]
mod tests {
    use koke_resource::retire::GpuPoint;
    use smithay::{
        backend::renderer::{Color32F, Frame, Renderer},
        utils::{Rectangle, Transform},
    };

    use super::{
        FenceKind, RecordedFrame, RecordedOp, RecordingError, RecordingFramebuffer,
        RecordingOutputRenderer, RecordingRenderer,
    };
    use crate::output::PresentRenderer;

    #[test]
    fn output_view_shares_context_and_log_with_its_renderer() {
        let mut renderer = RecordingRenderer::new();
        let mut framebuffer = RecordingFramebuffer::new((10, 10).into());
        let context_id = renderer.context_id();
        let area = Rectangle::from_size((10, 10).into());
        let color = Color32F::new(1.0, 1.0, 1.0, 1.0);

        let mut view = RecordingOutputRenderer::new(&mut renderer);
        assert!(view.context_id() == context_id);
        let mut frame = view
            .render(&mut framebuffer, (10, 10).into(), Transform::_90)
            .expect("the recording renderer does not fail");
        assert_eq!(frame.transformation(), Transform::_90);
        frame
            .draw_solid(area, &[area], color)
            .expect("the recording renderer does not fail");
        let sync = frame
            .finish()
            .expect("the recording renderer does not fail");

        assert!(sync.is_reached());
        assert_eq!(
            renderer.frames(),
            [RecordedFrame {
                output_size: (10, 10).into(),
                transform: Transform::_90,
                ops: vec![RecordedOp::Solid {
                    dst: area,
                    damage: vec![area],
                    color,
                }],
            }]
        );
    }

    #[test]
    fn fail_next_finish_fails_one_frame_that_still_records() {
        let mut renderer = RecordingRenderer::new();
        let mut framebuffer = RecordingFramebuffer::new((10, 10).into());
        let area = Rectangle::from_size((10, 10).into());
        let color = Color32F::new(1.0, 1.0, 1.0, 1.0);
        renderer.fail_next_finish();

        let mut outcomes = Vec::new();
        for _ in 0..2 {
            let mut frame = renderer
                .render(&mut framebuffer, (10, 10).into(), Transform::Normal)
                .expect("only finish fails");
            frame
                .draw_solid(area, &[area], color)
                .expect("only finish fails");
            outcomes.push(frame.finish().map(|sync| sync.is_reached()));
        }

        assert!(
            matches!(outcomes[..], [Err(RecordingError::Injected), Ok(true)]),
            "{outcomes:?}"
        );
        let drawn = RecordedFrame {
            output_size: (10, 10).into(),
            transform: Transform::Normal,
            ops: vec![RecordedOp::Solid {
                dst: area,
                damage: vec![area],
                color,
            }],
        };
        assert_eq!(renderer.frames(), [drawn.clone(), drawn]);
    }

    /// A renderer on a fake device takes its points after the device's last one and submits
    /// them to it; `lose_at_finish` fails the chosen frame and loses the device.
    #[test]
    fn frames_on_a_fake_gpu_submit_to_it_until_it_is_lost() {
        use crate::app::completion::GpuTimeline;
        use crate::testkit::fake_gpu::FakeGpu;

        let gpu = FakeGpu::starting_at(GpuPoint::new(40));
        let mut renderer = RecordingRenderer::on_gpu(gpu.clone());
        let mut framebuffer = RecordingFramebuffer::new((4, 4).into());
        renderer.lose_at_finish(2);
        let mut finish = |renderer: &mut RecordingRenderer| {
            renderer
                .render(&mut framebuffer, (4, 4).into(), Transform::Normal)
                .expect("only finish fails")
                .finish()
                .map(|sync| <RecordingRenderer as PresentRenderer>::completion_point(&sync))
        };

        assert!(matches!(
            finish(&mut renderer),
            Ok(Some(p)) if p == GpuPoint::new(41)
        ));
        assert_eq!(gpu.last_submitted(), GpuPoint::new(41));
        assert!(!gpu.is_lost());
        assert!(matches!(
            finish(&mut renderer),
            Err(RecordingError::DeviceLost)
        ));
        assert!(gpu.is_lost());
        assert_eq!(
            gpu.last_submitted(),
            GpuPoint::new(41),
            "no point handed out"
        );
        assert!(
            matches!(finish(&mut renderer), Ok(Some(p)) if p == GpuPoint::new(42)),
            "one frame only"
        );
    }

    /// C10: each finished frame's fence is of the kind set when it finished; `signal_fences`
    /// completes the pending ones.
    #[test]
    fn recording_fence_modes_export_as_configured() {
        fn finish(renderer: &mut RecordingRenderer) -> smithay::backend::renderer::sync::SyncPoint {
            let mut framebuffer = RecordingFramebuffer::new((4, 4).into());
            let frame = renderer
                .render(&mut framebuffer, (4, 4).into(), Transform::Normal)
                .expect("rendering never fails");
            frame.finish().expect("finishing never fails")
        }
        fn readable(fd: &std::os::fd::OwnedFd) -> bool {
            let mut fds = [rustix::event::PollFd::new(fd, rustix::event::PollFlags::IN)];
            let now = rustix::event::Timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            rustix::event::poll(&mut fds, Some(&now)).expect("poll") == 1
        }
        let mut renderer = RecordingRenderer::new();

        let signaled = finish(&mut renderer);
        renderer.set_fence_kind(FenceKind::Pipe);
        let piped = finish(&mut renderer);
        renderer.set_fence_kind(FenceKind::PendingExportFails);
        let failing = finish(&mut renderer);
        let later = finish(&mut renderer);

        assert!(signaled.is_reached(), "the default fence is signaled");
        assert!(!signaled.is_exportable());
        assert!(signaled.export().is_none());
        assert!(
            !piped.is_reached(),
            "a pipe fence is pending until signaled"
        );
        assert!(piped.is_exportable());
        let exported = piped.export().expect("a pipe fence exports its read end");
        assert!(!readable(&exported), "the export is pending as well");
        assert!(!failing.is_reached());
        assert!(failing.is_exportable(), "it claims to be exportable");
        assert!(failing.export().is_none(), "but exports nothing");
        assert!(!later.is_reached(), "the kind stays for later frames");
        let points: Vec<_> = [&signaled, &piped, &failing, &later]
            .map(RecordingRenderer::completion_point)
            .into_iter()
            .collect();
        assert_eq!(points, [1, 2, 3, 4].map(|p| Some(GpuPoint::new(p))));

        renderer.signal_fences();

        assert!(piped.is_reached() && failing.is_reached() && later.is_reached());
        assert!(readable(&exported), "the exported fd is signaled too");
        assert!(
            piped.export().is_some(),
            "a signaled pipe fence still exports"
        );
        assert!(failing.export().is_none());
        assert_eq!(piped.wait(), Ok(()));
        assert_eq!(failing.wait(), Ok(()));
    }

    mod resources {
        use koke_geom::{Framebuffer, Size as GeomSize};
        use koke_resource::retire::GpuPoint;
        use smithay::backend::allocator::format::FormatSet;
        use smithay::backend::allocator::{Allocator, Format, Fourcc, Modifier};
        use smithay::backend::renderer::{
            Bind, Color32F, Frame, ImportDma, ImportMem, Renderer, Texture,
        };
        use smithay::utils::{Rectangle, Transform};

        use super::super::{
            RecordedFrame, RecordedOp, RecordingFramebuffer, RecordingOutputRenderer,
            RecordingRenderer,
        };
        use crate::output::{OutputViewSource, PresentRenderer};
        use crate::testkit::fake_scene::FakeOutputScene;
        use crate::testkit::memfd::MemfdAllocator;

        #[test]
        fn bind_and_imports_are_recorded_in_call_order() {
            let mut renderer = RecordingRenderer::new();
            let mut target = MemfdAllocator::new()
                .create_buffer(8, 6, Fourcc::Xrgb8888, &[Modifier::Linear])
                .expect("a memfd dmabuf");
            let client = MemfdAllocator::new()
                .create_buffer(4, 2, Fourcc::Argb8888, &[Modifier::Linear])
                .expect("a memfd dmabuf");
            let region = Rectangle::new((1, 0).into(), (2, 2).into());

            let mut view = RecordingOutputRenderer::new(&mut renderer);
            let framebuffer = view.bind(&mut target).expect("binding never fails");
            let memory = view
                .import_memory(&[0; 4 * 2 * 4], Fourcc::Abgr8888, (4, 2).into(), false)
                .expect("importing never fails");
            view.update_memory(&memory, &[0; 4 * 2 * 4], region)
                .expect("updating never fails");
            let texture = view
                .import_dmabuf(&client, Some(&[region]))
                .expect("importing never fails");

            assert_eq!(framebuffer, RecordingFramebuffer::new((8, 6).into()));
            assert_eq!(
                (
                    memory.id(),
                    memory.size(),
                    memory.format(),
                    memory.y_invert()
                ),
                (0, (4, 2).into(), Some(Fourcc::Abgr8888), false)
            );
            assert_eq!(
                (texture.id(), texture.size(), texture.format()),
                (1, (4, 2).into(), Some(Fourcc::Argb8888))
            );
            assert_eq!(
                renderer.resource_ops(),
                [
                    RecordedOp::Bind {
                        size: (8, 6).into(),
                        format: Format {
                            code: Fourcc::Xrgb8888,
                            modifier: Modifier::Linear,
                        },
                    },
                    RecordedOp::ImportMemory {
                        size: (4, 2).into(),
                        format: Fourcc::Abgr8888,
                        flipped: false,
                    },
                    RecordedOp::UpdateMemory { region },
                    RecordedOp::ImportDmabuf {
                        size: (4, 2).into(),
                        format: Format {
                            code: Fourcc::Argb8888,
                            modifier: Modifier::Linear,
                        },
                        damage: Some(vec![region]),
                    },
                ]
            );
            assert!(renderer.frames().is_empty());
        }

        #[test]
        fn flipped_memory_import_is_y_inverted() {
            let mut renderer = RecordingRenderer::new();

            let texture = renderer
                .import_memory(&[0; 4], Fourcc::Xrgb8888, (1, 1).into(), true)
                .expect("importing never fails");

            assert!(texture.y_invert());
        }

        #[test]
        fn texture_draws_record_every_argument_and_the_frame_space() {
            let mut renderer = RecordingRenderer::new();
            let texture = renderer
                .import_memory(&[0; 6 * 4 * 4], Fourcc::Argb8888, (6, 4).into(), true)
                .expect("importing never fails");
            let mut framebuffer = RecordingFramebuffer::new((30, 20).into());
            let src = Rectangle::new((0.5, 1.0).into(), (4.0, 2.5).into());
            let dst = Rectangle::new((3, 4).into(), (8, 5).into());
            let damage = [Rectangle::new((1, 1).into(), (2, 2).into())];
            let opaque = [Rectangle::new((0, 0).into(), (4, 5).into())];

            let mut frame = renderer
                .render(&mut framebuffer, (30, 20).into(), Transform::Flipped270)
                .expect("rendering never fails");
            frame
                .render_texture_from_to(&texture, src, dst, &damage, &opaque, Transform::_180, 0.75)
                .expect("drawing never fails");
            drop(frame);

            assert_eq!(
                renderer.frames(),
                [RecordedFrame {
                    output_size: (30, 20).into(),
                    transform: Transform::Flipped270,
                    ops: vec![RecordedOp::Texture {
                        texture,
                        src,
                        dst,
                        damage: damage.to_vec(),
                        opaque_regions: opaque.to_vec(),
                        src_transform: Transform::_180,
                        alpha: 0.75,
                    }],
                }]
            );
        }

        #[test]
        fn finished_frames_complete_at_consecutive_points() {
            let mut renderer = RecordingRenderer::new();
            let mut framebuffer = RecordingFramebuffer::new((4, 4).into());
            let area = Rectangle::from_size((4, 4).into());

            let mut points = Vec::new();
            for _ in 0..3 {
                let mut view = RecordingOutputRenderer::new(&mut renderer);
                let mut frame = view
                    .render(&mut framebuffer, (4, 4).into(), Transform::Normal)
                    .expect("rendering never fails");
                frame
                    .clear(Color32F::BLACK, &[area])
                    .expect("clearing never fails");
                let sync = frame.finish().expect("finishing never fails");
                points.push(RecordingOutputRenderer::completion_point(&sync));
            }
            let unfinished = renderer
                .render(&mut framebuffer, (4, 4).into(), Transform::Normal)
                .expect("rendering never fails");
            drop(unfinished);
            let mut frame = renderer
                .render(&mut framebuffer, (4, 4).into(), Transform::Normal)
                .expect("rendering never fails");
            frame
                .clear(Color32F::BLACK, &[area])
                .expect("clearing never fails");
            let sync = frame.finish().expect("finishing never fails");

            assert_eq!(points, [1, 2, 3].map(|p| Some(GpuPoint::new(p))));
            assert_eq!(
                RecordingRenderer::completion_point(&sync),
                Some(GpuPoint::new(4))
            );
        }

        #[test]
        fn supported_formats_are_set_by_the_test() {
            let xrgb = Format {
                code: Fourcc::Xrgb8888,
                modifier: Modifier::Linear,
            };
            let listed = |set: Option<FormatSet>| -> Vec<Format> {
                set.expect("the recording renderer reports its formats")
                    .iter()
                    .copied()
                    .collect()
            };
            let mut renderer = RecordingRenderer::new();
            assert_eq!(listed(renderer.supported_formats()), []);

            renderer.set_supported_formats([xrgb].into_iter().collect());

            let view = RecordingOutputRenderer::new(&mut renderer);
            assert_eq!(listed(view.supported_formats()), [xrgb]);
            assert_eq!(listed(Some(view.dmabuf_formats())), [xrgb]);
        }

        #[test]
        fn fake_scene_view_records_into_its_renderer() {
            let mut renderer = RecordingRenderer::new();
            let mut scene = FakeOutputScene::new(
                GeomSize::<i32, Framebuffer>::new(4, 4).expect("a valid size"),
            );
            let mut framebuffer = RecordingFramebuffer::new((4, 4).into());
            let context_id = renderer.context_id();

            let mut view = renderer.view(&mut scene);
            assert!(view.context_id() == context_id);
            let frame = view
                .render(&mut framebuffer, (4, 4).into(), Transform::Normal)
                .expect("rendering never fails");
            drop(frame);

            assert_eq!(
                renderer.frames(),
                [RecordedFrame {
                    output_size: (4, 4).into(),
                    transform: Transform::Normal,
                    ops: Vec::new(),
                }]
            );
        }
    }
}

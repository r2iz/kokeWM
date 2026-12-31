// SPDX-License-Identifier: GPL-3.0-or-later
//! The adapter's renderer: koke-render plus the caches and state shared by every output.
//! It implements no Smithay trait; its per-output views do.

pub(crate) mod capture;
pub(crate) mod generation;
pub(crate) mod layers;
pub(crate) mod shared_scenes;
pub(crate) mod shm;
mod sky;
pub(crate) mod snapshots;
pub(crate) mod thumbnails;
mod ui_textures;

use std::sync::Arc;
use std::time::Duration;

use koke_color::Lut3;
use koke_geom::{Framebuffer, Rect, Size};
use koke_gpu::{CapabilityTable, GpuDevice, ImportFault, SyncFile};
use koke_render::ops::{DrawOp, Premultiplied};
use koke_render::{FrameRecorder, RenderError, RenderTarget};
use koke_resource::census::{CensusKey, Tracked};
use smithay::backend::allocator::dmabuf::{Dmabuf, WeakDmabuf};
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::utils::Buffer as ClientBuffer;
use smithay::backend::renderer::{ContextId, DebugFlags, Texture as _};
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::utils::{Buffer, Rectangle, Size as SmithaySize};
use smithay::wayland::compositor::SurfaceData;

use self::capture::CaptureImages;
use self::generation::{OffscreenImage, OffscreenInputs};
use self::shared_scenes::SharedSceneTable;
use self::shm::ShmBuffer;
use self::snapshots::{LastImport, SnapshotTable};
use self::thumbnails::ThumbnailTable;
use super::cache::{
    DMABUF_CACHE, ImportCache, ImportLimits, SURFACE_TEXTURES, SurfaceTextureCache,
    SurfaceTextureToken, TARGET_CACHE, UNUSABLE_DMABUFS,
};
use super::coverage::SceneFrame;
use super::error::VkSmithayError;
use super::fence::fence_to_wait;
use super::formats::{
    FormatUse, ModifierPolicy, RendererFormats, fourcc_to_gpu, max_edge, mem_row_bytes, shm_format,
    with_dmabuf_desc,
};
use super::frame::{FrameCaptures, VkFrame};
use super::frame_ops::{FrameSpace, TextureFilters};
use super::scene::OutputScene;
use super::texture::{VkFramebuffer, VkTexture};
use super::texture_table::{TEXTURES, TextureTable};
use super::view::OutputRenderer;
use crate::geom_bridge::{
    buffer_rect_from_smithay, buffer_size_from_smithay, buffer_size_to_smithay,
};
use crate::output::capture::CaptureEncode;
use crate::output::{OutputSceneOps, OutputViewSource};

/// The renderer shared by every output.
///
/// Its three caches (client dmabuf textures, render targets, persistent shm textures) key
/// their entries without keeping buffers alive, and count them in the device's census.
/// `sweep_caches` drops the entries whose buffers are gone; `maintain_imports` also lets go
/// of the client textures' imports that no frame used for a while, and of the least
/// recently used past their bound (`ImportLimits::CLIENT_TEXTURES`); `forget_dmabuf` drops
/// a destroyed wl_buffer's imports at once; `invalidate_caches` drops every entry. Dropped
/// GPU objects are retired as usual.
///
/// Its texture table owns every texture it hands out: the `VkTexture`s are handles, which
/// its frames resolve. A texture lives while a copy of its handle does (in a cache, in
/// Smithay's per-surface maps, in an element), until the next sweep, and at the latest
/// until the renderer is dropped: so a dropped renderer leaves nothing of its device in the
/// handles that outlive it (ADR-021). So does every offscreen image (layers and snapshots):
/// a texture of the table while a handle lives, then back in koke-render's pool, which the
/// renderer owns too (ADR-005's M4 addendum, 3).
#[derive(Debug)]
pub(crate) struct VkRenderer {
    renderer: koke_render::Renderer,
    context_id: ContextId<VkTexture>,
    filters: TextureFilters,
    debug_flags: DebugFlags,
    /// With the start-up check of the client formats it samples from (ADR-029 decision 30);
    /// a rebuilt device must give the same (decision 38).
    formats: RendererFormats,
    peer_scanout: Option<FormatSet>,
    dmabuf_textures: ImportCache<VkTexture>,
    /// The client dmabufs found unusable (koke-gpu's `ImportFault::Unusable`): never
    /// imported again while they live, drawn as [`Self::blank`].
    unusable: ImportCache<()>,
    /// The stand-in of a client dmabuf that cannot be drawn, made at its first use.
    blank: Option<VkTexture>,
    dmabuf_targets: ImportCache<RenderTarget>,
    /// The image-copy frames' dmabufs, imported with their users awaited by the app
    /// (`CaptureDest::AwaitedDmabuf`; ADR-010 decision 11 as amended by CP-M3-1b's E1-01).
    awaited_targets: ImportCache<RenderTarget>,
    surface_textures: SurfaceTextureCache<VkTexture>,
    textures: TextureTable<koke_render::Texture>,
    pending_waits: Vec<SyncFile>,
    /// The delay pipeline's iterations before every frame (`--debug-gpu-delay`).
    gpu_delay: u32,
    /// The captures' own images (the shm path; ADR-010 decision 11).
    capture_images: CaptureImages,
    /// The client buffers that pending offscreen draws read (`renderer::generation`).
    offscreen_inputs: OffscreenInputs<koke_render::OffscreenDraw, ClientBuffer>,
    /// The snapshots of closed windows, by key (`renderer::snapshots`).
    snapshots: SnapshotTable,
    /// The thumbnails of windows, by key (`renderer::thumbnails`).
    thumbnails: ThumbnailTable,
    /// The scenes other outputs' frames draw, by key (`renderer::shared_scenes`).
    shared_scenes: SharedSceneTable,
    /// The user pipelines its frames' user draws draw with (`set_user_pipelines`): the
    /// generation's table, which a rebuilt renderer starts without.
    user_pipelines: Option<std::rc::Rc<dyn koke_render::UserPipelineLookup>>,
    /// The users' draws the latest frame drew (`take_user_drawn`).
    user_drawn: Vec<koke_render::UserDrawKey>,
    /// How many offscreen images it leased (`create_offscreen`), wrapping.
    offscreen_leases: usize,
}

impl VkRenderer {
    /// Wraps `r`, with the formats filtered by `policy`, no client format checked: clients
    /// get no 10-bit, half-float or YUV buffer. For the GPU tests' renderers; the app's are
    /// made by `app::render_device`, which checks the client formats.
    #[cfg(feature = "gpu-tests")]
    pub(crate) fn new(r: koke_render::Renderer, policy: ModifierPolicy) -> Self {
        Self::with_client_formats(r, policy, CapabilityTable::default())
    }

    /// Wraps `r`, with the formats filtered by `policy`, sampling the client formats that
    /// the start-up check `client` supports (`GpuDevice::check_client_formats`, its YCbCr
    /// pairs then drawn by `Renderer::check_ycbcr_formats`: a YCbCr pair it supports is
    /// advertised).
    pub(crate) fn with_client_formats(
        r: koke_render::Renderer,
        policy: ModifierPolicy,
        client: CapabilityTable,
    ) -> Self {
        let formats = RendererFormats::new(r.gpu().formats(), client, policy);
        let textures = TextureTable::new(r.gpu().epoch());
        Self {
            renderer: r,
            context_id: ContextId::new(),
            filters: TextureFilters::default(),
            debug_flags: DebugFlags::empty(),
            formats,
            peer_scanout: None,
            dmabuf_textures: ImportCache::bounded(ImportLimits::CLIENT_TEXTURES),
            unusable: ImportCache::new(),
            blank: None,
            dmabuf_targets: ImportCache::new(),
            awaited_targets: ImportCache::new(),
            surface_textures: SurfaceTextureCache::new(),
            textures,
            pending_waits: Vec::new(),
            gpu_delay: 0,
            capture_images: CaptureImages::default(),
            offscreen_inputs: OffscreenInputs::default(),
            snapshots: SnapshotTable::default(),
            thumbnails: ThumbnailTable::default(),
            shared_scenes: SharedSceneTable::default(),
            user_pipelines: None,
            user_drawn: Vec::new(),
            offscreen_leases: 0,
        }
    }

    /// The pipelines of the users' draws (effects' and fills') the latest frame drew, as its
    /// common budget let them (koke-render's `Encoded::user_drawn`; J-7397): empty after a
    /// frame that submitted nothing, and once taken.
    pub(crate) fn take_user_drawn(&mut self) -> Vec<koke_render::UserDrawKey> {
        std::mem::take(&mut self.user_drawn)
    }

    /// The user pipelines of this generation (m7-plan 4.7): the app asks for them and takes
    /// them over; the frames look them up through what [`Self::set_user_pipelines`] gives.
    pub(crate) fn user_pipelines(&self) -> &koke_render::UserPipelines {
        self.renderer.user_pipelines()
    }

    /// [`Self::user_pipelines`], to ask for and take over pipelines.
    pub(crate) fn user_pipelines_mut(&mut self) -> &mut koke_render::UserPipelines {
        self.renderer.user_pipelines_mut()
    }

    /// The user pipelines its frames' user draws draw with from now on (m7-plan 4.7: the
    /// generation's built pipelines, which the main loop only looks up; the app hands each
    /// generation its own, and a rebuilt renderer starts without); `None`: every user draw
    /// draws its fallback, as before the lookup is given.
    pub(crate) fn set_user_pipelines(
        &mut self,
        users: Option<std::rc::Rc<dyn koke_render::UserPipelineLookup>>,
    ) {
        self.user_pipelines = users;
    }

    /// Keeps the GPU busy for about `delay` before every frame from now on
    /// (`--debug-gpu-delay`; zero for none). Fails past koke-render's largest delay of a
    /// frame (about 40 ms on the A770), leaving the delay as it was.
    pub(crate) fn set_gpu_delay(&mut self, delay: Duration) -> Result<(), VkSmithayError> {
        self.gpu_delay = delay_iterations(delay)?;
        Ok(())
    }

    /// Sets the offscreen pool's budget (koke-render's `Renderer::set_offscreen_budget`): for
    /// the GPU tests whose pool refuses images (judgment-log 142.8, T-K6.8).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn set_offscreen_budget(&mut self, bytes: u64) {
        self.renderer.set_offscreen_budget(bytes);
    }

    /// The device.
    pub(crate) fn gpu(&self) -> &GpuDevice {
        self.renderer.gpu()
    }

    /// The GPU time of each pass of the frame submitted as `point` (m3-plan Z3). Never
    /// blocks.
    pub(crate) fn frame_times(
        &self,
        point: koke_resource::retire::GpuPoint,
    ) -> koke_render::FrameTimes {
        self.renderer.frame_times(point)
    }

    /// The longest edge of a render target of `format` that every one of `modifiers` the
    /// device renders `format` to supports, so a target of that edge fits whichever of them
    /// an allocator picks; for the size limit of host buffers (with the caller's own cap,
    /// such as 8192).
    ///
    /// The smallest image `max_extent` over those modifiers, and at most the device's
    /// largest render target (`GpuDevice::max_render_size`); modifiers the device does not
    /// render `format` to are ignored, and 0 means it renders to none of them.
    pub(crate) fn max_target_edge(&self, format: DrmFourcc, modifiers: &[DrmModifier]) -> u32 {
        max_edge(
            self.gpu().formats().render_modifiers(fourcc_to_gpu(format)),
            modifiers,
            self.gpu().max_render_size(),
        )
    }

    /// The render node's device number (for `DmabufFeedbackBuilder::new`).
    pub(crate) fn main_device(&self) -> u64 {
        self.gpu().info().render_node.as_dev()
    }

    /// The formats the renderer can render to, filtered by the policy (for
    /// `DrmCompositor::new` and the host's formats).
    pub(crate) fn render_formats(&self) -> FormatSet {
        self.peer_scanout
            .as_ref()
            .unwrap_or(&self.formats.render)
            .clone()
    }

    /// Negotiate only portable SDR slots for a separate KMS GPU. Do not
    /// expose the staging path to capture clients or change sample feedback.
    pub(crate) fn use_peer_scanout(&mut self) {
        let formats = [DrmFourcc::Xrgb8888, DrmFourcc::Argb8888]
            .into_iter()
            .map(|code| smithay::backend::allocator::Format {
                code,
                modifier: DrmModifier::Linear,
            })
            .filter(|f| {
                self.formats.render.contains(f)
                    || (self.formats.sample.contains(f)
                        && self.formats.render.iter().any(|r| {
                            r.code == f.code
                                && koke_gpu::Modifier(u64::from(r.modifier))
                                    .is_nvidia_block_linear_uncompressed()
                        }))
            })
            .collect();
        self.peer_scanout = Some(formats);
    }

    /// The formats the renderer can sample (for the linux-dmabuf feedback).
    pub(crate) fn dmabuf_formats(&self) -> FormatSet {
        self.formats.sample.clone()
    }

    /// The start-up check of the client formats the renderer samples from.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn client_formats(&self) -> &CapabilityTable {
        self.formats.client()
    }

    /// The client formats the renderer does not sample because their start-up check did not
    /// finish (J-2859; kokectl's `output status`).
    pub(crate) fn unchecked_client_formats(&self) -> Vec<smithay::backend::allocator::Format> {
        self.formats.unchecked()
    }

    /// The formats the renderer renders and samples, and the check they came from.
    pub(crate) fn formats(&self) -> &RendererFormats {
        &self.formats
    }

    /// Imports `d` into the texture cache (from the app's deferred dmabuf import check), as
    /// not used until a frame imports it ([`Self::maintain_imports`]). One found unusable
    /// (koke-gpu's `ImportFault::Unusable`, on a device that is not lost) is remembered as
    /// such while it lives: frames draw [`Self::blank`] for it without importing it again.
    pub(crate) fn import_dmabuf(&mut self, d: &Dmabuf) -> Result<(), VkSmithayError> {
        if self.dmabuf_textures.get(d).is_none()
            && let Err(e) = self.import_texture(d)
        {
            self.note_unusable(d, &e);
            return Err(e);
        }
        Ok(())
    }

    /// Remembers `d` as unusable if `e`, the failure of its import, says so and the device
    /// is not lost (a lost device's failures say nothing of the buffer).
    fn note_unusable(&mut self, d: &Dmabuf, e: &VkSmithayError) {
        let lost = matches!(self.gpu().completed(), Err(koke_gpu::GpuError::DeviceLost));
        if FailedImport::of(e.import_fault(), lost) == FailedImport::BlankRemembered {
            let tracked = self.track(UNUSABLE_DMABUFS);
            self.unusable.insert(d, (), tracked);
        }
    }

    /// The stand-in of a client dmabuf that cannot be drawn: a 1 x 1 opaque black texture,
    /// made once per renderer, which frames draw as opaque black whatever the color of its
    /// surface ([`VkTexture::is_blank`]). Smithay keeps it as the surface's texture until
    /// the next commit, so a surface showing such a buffer neither fails nor logs every
    /// frame.
    fn blank(&mut self) -> Result<VkTexture, VkSmithayError> {
        if let Some(blank) = &self.blank {
            return Ok(blank.clone());
        }
        let size = SmithaySize::<i32, Buffer>::from((1, 1));
        let blank = self
            .import_memory(&[0, 0, 0, 0xff], DrmFourcc::Xrgb8888, size, false)?
            .into_blank();
        self.blank = Some(blank.clone());
        Ok(blank)
    }

    /// Drops the imports of the dmabuf `d` from every cache at once (its wl_buffer was
    /// destroyed); a texture still held lives on until its handles go.
    pub(crate) fn forget_dmabuf(&mut self, d: &WeakDmabuf) {
        self.dmabuf_textures.forget(d);
        self.unusable.forget(d);
        self.dmabuf_targets.forget(d);
        self.awaited_targets.forget(d);
    }

    /// The client textures' cache maintenance at `now` (from the app's idle maintenance,
    /// about every second): lets go of the imports no frame used for longer than the idle
    /// limit, then of the least recently used while over the bound (Note 5 of the M6
    /// notes), then of the textures whose handles are all gone. A texture a surface or a
    /// drawn frame still holds lives on; its buffer is imported again at its next use.
    pub(crate) fn maintain_imports(&mut self, now: koke_time::MonoTime) {
        self.dmabuf_textures.sweep(now);
        self.sweep_textures();
    }

    /// Creates the scene of an output.
    pub(crate) fn create_output_scene(
        &mut self,
        size: Size<i32, Framebuffer>,
    ) -> Result<OutputScene, VkSmithayError> {
        Ok(OutputScene::new(self.renderer.create_scene(size)?))
    }

    /// Drops cache entries whose buffers are gone, then the textures whose handles are all
    /// gone, giving the offscreen images back to the pool (from the app's idle maintain
    /// timer, from `cleanup_texture_cache` and at the start of each frame).
    pub(crate) fn sweep_caches(&mut self) {
        self.dmabuf_textures.sweep_gone();
        self.unusable.sweep_gone();
        self.dmabuf_targets.sweep_gone();
        self.awaited_targets.sweep_gone();
        self.surface_textures.sweep();
        self.sweep_textures();
        self.capture_images.sweep();
    }

    /// Drops every cache entry, also those whose buffers are alive (`invalidate_caches`),
    /// then the textures whose handles are all gone.
    pub(crate) fn invalidate_caches(&mut self) {
        self.dmabuf_textures.clear();
        self.unusable.clear();
        self.dmabuf_targets.clear();
        self.awaited_targets.clear();
        self.surface_textures.clear();
        self.sweep_textures();
        self.capture_images.clear();
    }

    /// Drops the textures whose handles are all gone; the offscreen images go back to the
    /// pool.
    fn sweep_textures(&mut self) {
        self.snapshots.sweep();
        self.thumbnails.sweep();
        self.shared_scenes.sweep();
        let renderer = &mut self.renderer;
        self.textures
            .sweep_with(|texture| renderer.return_offscreen(texture));
    }

    /// Submits pending uploads when no frame follows.
    pub(crate) fn flush_uploads(
        &mut self,
    ) -> Result<Option<koke_resource::retire::GpuPoint>, VkSmithayError> {
        Ok(self.renderer.flush_uploads()?.map(|fence| fence.point()))
    }

    /// Ends this renderer for good, as when a device rebuild replaces it: drops it, and
    /// retires its Smithay context, so that each surface drops its texture handle and commit
    /// mark for it at the surface's next import (Smithay patch 8). Its generation's
    /// offscreen images, pending draws and the client buffers they read go with it: the
    /// rebuild retires it only once the old device's work is proven done (ADR-021).
    pub(crate) fn retire(self) {
        self.context_id.retire();
    }

    /// The context of every texture of this renderer, shared by all its views.
    pub(super) fn context_id(&self) -> ContextId<VkTexture> {
        self.context_id.clone()
    }

    /// The filters that frames sample textures with.
    pub(super) fn filters_mut(&mut self) -> &mut TextureFilters {
        &mut self.filters
    }

    /// The debug flags, kept and returned (they change nothing).
    pub(super) fn debug_flags(&self) -> DebugFlags {
        self.debug_flags
    }

    /// Keeps `flags` (see [`VkRenderer::debug_flags`]).
    pub(super) fn set_debug_flags(&mut self, flags: DebugFlags) {
        self.debug_flags = flags;
    }

    /// Makes the next submitted frame wait for `sync` on the GPU (`Renderer::wait`). The
    /// fence stays pending until a frame that waits for it is submitted: a frame that fails
    /// or is dropped leaves it to the next frame. A pending fence that has signaled is
    /// dropped when a frame starts.
    pub(super) fn wait(&mut self, sync: &SyncPoint) -> Result<(), VkSmithayError> {
        self.pending_waits
            .extend(fence_to_wait(sync, self.gpu().id())?);
        Ok(())
    }

    /// The texture of the client dmabuf `d`: cached, or imported if the policy allows its
    /// format and modifier for sampling.
    ///
    /// Imported with its writers awaited (`import_awaited_texture`): frames sample a client
    /// buffer only through a commit that `app::implicit_sync` applied once the buffer was
    /// ready (its implicit write fence signalled, or its acquire point), so they do not wait
    /// for its implicit fences on the GPU. A client that writes its buffer after the commit
    /// then tears its own pixels instead of holding the one queue of every output. A commit
    /// whose wait could not be made (resource exhaustion) is never applied: its client is
    /// disconnected (`app::implicit_sync`).
    ///
    /// A use of the import: the cache keeps it as the most recently used.
    ///
    /// A buffer that cannot be drawn is [`Self::blank`], not an error (dog3): one remembered
    /// as unusable is not imported again; one whose import fails as unusable is remembered;
    /// one whose import runs out of a resource is tried again at the surface's next commit.
    /// A lost device's failure, and a client's malformed buffer, are errors.
    pub(super) fn dmabuf_texture(&mut self, d: &Dmabuf) -> Result<VkTexture, VkSmithayError> {
        if let Some(texture) = self.dmabuf_textures.get_used(d) {
            return Ok(texture.clone());
        }
        if self.unusable.get(d).is_some() {
            return self.blank();
        }
        match self.import_texture(d) {
            Ok(texture) => {
                self.dmabuf_textures.get_used(d);
                Ok(texture)
            }
            Err(e) => {
                let lost = matches!(self.gpu().completed(), Err(koke_gpu::GpuError::DeviceLost));
                match FailedImport::of(e.import_fault(), lost) {
                    FailedImport::Fail => Err(e),
                    after => {
                        if after == FailedImport::BlankRemembered {
                            self.note_unusable(d, &e);
                        }
                        tracing::debug!(%e, "a client dmabuf is drawn as black");
                        self.blank()
                    }
                }
            }
        }
    }

    /// Imports the client dmabuf `d` as a texture ([`Self::import_uncached`]) and caches it
    /// as not used yet.
    fn import_texture(&mut self, d: &Dmabuf) -> Result<VkTexture, VkSmithayError> {
        let texture = self.import_uncached(d)?;
        self.dmabuf_textures
            .insert(d, texture.clone(), self.track(DMABUF_CACHE));
        Ok(texture)
    }

    /// Imports the client dmabuf `d` as a texture, with its writers awaited, if its planes
    /// are dma-bufs and the policy allows its format and modifier for sampling; no cache
    /// keeps it. A plane that is not a dma-buf is the client's fault whatever else the
    /// buffer is, so it is checked first.
    fn import_uncached(&mut self, d: &Dmabuf) -> Result<VkTexture, VkSmithayError> {
        with_dmabuf_desc(d, |desc| desc.check_fds()).map_err(RenderError::from)?;
        let format = self.formats.check(FormatUse::Sample, d)?;
        let texture = with_dmabuf_desc(d, |desc| self.renderer.import_awaited_texture(desc))?;
        Ok(self.keep(texture, format.code, d.y_inverted()))
    }

    /// The texture a snapshot's copy draws of the client dmabuf `d`, whose commit no frame
    /// drew (judgment-log 141): its cached import (not counted as a use), else an import of
    /// its own that no cache keeps, so that a destroyed wl_buffer's imports stay dropped;
    /// `None` for a buffer the renderer cannot draw (remembered as unusable, or found so
    /// now: frames draw it black), whose stand-in it does not make. Stages no upload. A lost
    /// device's failure, a client's malformed buffer and a resource that ran out are errors
    /// (the copy leaves the surface out: [`FailedImport::copied_black`]).
    fn snapshot_dmabuf(&mut self, d: &Dmabuf) -> Result<Option<VkTexture>, VkSmithayError> {
        if let Some(texture) = self.dmabuf_textures.get(d) {
            return Ok(Some(texture.clone()));
        }
        if self.unusable.get(d).is_some() {
            return Ok(None);
        }
        match self.import_uncached(d) {
            Ok(texture) => Ok(Some(texture)),
            Err(e) => {
                let lost = matches!(self.gpu().completed(), Err(koke_gpu::GpuError::DeviceLost));
                if FailedImport::of(e.import_fault(), lost).copied_black() {
                    Ok(None)
                } else {
                    Err(e)
                }
            }
        }
    }

    /// The render target of the dmabuf `d`: cached, or imported if the policy allows its
    /// format and modifier for rendering.
    pub(super) fn bind_target(&mut self, d: &Dmabuf) -> Result<RenderTarget, VkSmithayError> {
        let census = self.gpu().census().clone();
        if let Some(formats) = &self.peer_scanout {
            use smithay::backend::allocator::Buffer as _;
            let format = d.format();
            if !formats.contains(&format) {
                return Err(VkSmithayError::UnsupportedFormat {
                    fourcc: format.code,
                    modifier: format.modifier,
                });
            }
            if let Some(target) = self.dmabuf_targets.get(d) {
                return Ok(target.clone());
            }
            let target = with_dmabuf_desc(d, |desc| self.renderer.import_scanout(desc))?;
            self.dmabuf_targets
                .insert(d, target.clone(), census.track(TARGET_CACHE));
            return Ok(target);
        }
        bind_capture_target(
            &mut self.dmabuf_targets,
            &self.formats,
            &self.renderer,
            &census,
            d,
            false,
        )
    }

    /// A texture of `size` from `data` (rows of `size.w` pixels of `format`), whose rows are
    /// stored bottom-up if `flipped`: one of the compositor's own images (counted apart from
    /// the clients' textures). Not cached.
    pub(super) fn import_memory(
        &mut self,
        data: &[u8],
        format: DrmFourcc,
        size: SmithaySize<i32, Buffer>,
        flipped: bool,
    ) -> Result<VkTexture, VkSmithayError> {
        let layout = shm_format(format).ok_or(VkSmithayError::UnsupportedFormat {
            fourcc: format,
            modifier: DrmModifier::Linear,
        })?;
        let size = buffer_size_from_smithay(size).map_err(|_| VkSmithayError::InvalidSize)?;
        let texture =
            self.renderer
                .compositor_texture(layout, size, mem_row_bytes(size.w())?, data)?;
        Ok(self.keep(texture, format, flipped))
    }

    /// Uploads `region` of `data` (the whole texture's pixels) into `texture`;
    /// `StaleTexture` if this renderer did not issue it.
    pub(super) fn update_memory(
        &mut self,
        texture: &VkTexture,
        data: &[u8],
        region: Rectangle<i32, Buffer>,
    ) -> Result<(), VkSmithayError> {
        let texture = self.textures.resolve(texture)?;
        let stride = mem_row_bytes(texture.size().w())?;
        let region = buffer_rect_from_smithay(region).map_err(|_| VkSmithayError::InvalidSize)?;
        self.renderer
            .update_texture(texture, &[region], stride, data)?;
        Ok(())
    }

    /// The texture of the shm `buffer`. With the `surface`, it is the surface's persistent
    /// texture: made again when the buffer's size or format changes, otherwise only the
    /// `damage` rectangles are uploaded (all of it when `damage` is empty, as Smithay's
    /// GLES renderer does); the surface's [`LastImport`] then says what it holds. Without, a
    /// texture that is not cached. The pixels are copied at once, straight from the pool
    /// into the upload's staging memory (m3-plan Z4), so the client's pool can be released
    /// right away.
    ///
    /// The damage is relative to the surface's last import through this renderer, so any
    /// other import of the surface must
    /// [`surface_imported_as_dmabuf`](Self::surface_imported_as_dmabuf).
    /// A buffer larger than the device's largest texture is `ShmTooLarge` before its pool
    /// is read.
    pub(super) fn import_shm(
        &mut self,
        buffer: &WlBuffer,
        surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, Buffer>],
    ) -> Result<VkTexture, VkSmithayError> {
        let texture = self.filled_shm_texture(buffer, surface, damage)?;
        if let Some(surface) = surface {
            let filled = (texture.info().size, texture.format());
            let shm = filled.1.map(|format| (filled.0, format));
            LastImport::note(surface, self.context_id(), shm);
        }
        Ok(texture)
    }

    /// The texture of the shm `buffer`, its pixels copied from the pool: `surface`'s
    /// persistent texture (filled where `damage` says, or made again), or one no cache keeps
    /// ([`Self::import_shm`], which also notes what the surface's texture holds).
    fn filled_shm_texture(
        &mut self,
        buffer: &WlBuffer,
        surface: Option<&SurfaceData>,
        damage: &[Rectangle<i32, Buffer>],
    ) -> Result<VkTexture, VkSmithayError> {
        let shm = ShmBuffer::of(buffer)?;
        shm.check_size(self.gpu().max_texture_size())?;
        let copy = |staging: &mut koke_gpu::UploadStaging| {
            shm.copy_rows(buffer, &mut staging.rows_from(shm.stride))
        };
        let token = surface.map(|s| {
            s.data_map
                .get_or_insert_threadsafe(SurfaceTextureToken::new)
        });
        let cached = token
            .and_then(|token| self.surface_textures.get(token))
            .filter(|t| t.format() == Some(shm.format) && t.info().size == shm.size)
            .cloned();
        if let Some(texture) = cached {
            let whole = Rectangle::from_size(shm.size);
            let all = [whole];
            let damage = if damage.is_empty() { &all[..] } else { damage };
            let mut clipped = damage
                .iter()
                .filter_map(|d| d.intersection(whole))
                .filter_map(|d| buffer_rect_from_smithay(d).ok())
                .filter(|d| !d.is_empty());
            // Most clients report one damaged rectangle. Keep it on the stack.
            let single;
            let many;
            let damage = if damage.len() == 1 {
                single = clipped.next();
                single.as_slice()
            } else {
                many = clipped.collect::<Vec<_>>();
                many.as_slice()
            };
            if !damage.is_empty() {
                self.renderer.update_texture_filled_by(
                    self.textures.resolve(&texture)?,
                    damage,
                    copy,
                )?;
            }
            return Ok(texture);
        }
        let size = buffer_size_from_smithay(shm.size).map_err(|_| VkSmithayError::InvalidSize)?;
        let texture = self.renderer.texture_filled_by(shm.layout, size, copy)?;
        let texture = self.keep(texture, shm.format, false);
        if let Some(token) = token {
            let tracked = self.track(SURFACE_TEXTURES);
            self.surface_textures
                .insert(token, texture.clone(), tracked);
        }
        Ok(texture)
    }

    /// `surface` is imported as a dmabuf: its persistent shm texture is forgotten (its
    /// contents no longer follow the surface's damage), and its [`LastImport`] says so.
    pub(super) fn surface_imported_as_dmabuf(&mut self, surface: &SurfaceData) {
        if let Some(token) = surface.data_map.get::<SurfaceTextureToken>() {
            self.surface_textures.remove(token);
        }
        LastImport::note(surface, self.context_id(), None);
    }

    /// The LUT the next frame on `scene` is shown through, on the GPU by now: one that the GPU
    /// does not take is known before anything else is corrected with it. A lost device is the
    /// frame's to tell.
    pub(crate) fn settle_correction<'scene>(
        &mut self,
        scene: &'scene mut OutputScene,
    ) -> Option<&'scene Arc<Lut3>> {
        if let Err(e) = scene.prepare_correction(&mut self.renderer) {
            tracing::debug!(%e, "the output's LUT is not on the GPU yet");
        }
        scene.corrected_by()
    }

    /// Starts a frame that draws on `scene` and encodes into `framebuffer` with the scene's
    /// encode plan, in `space` (into the captures it carries only, for an offscreen
    /// framebuffer).
    /// Drops the cache entries whose buffers are gone first. An error if the framebuffer is
    /// not the size of the mode or of the scene.
    pub(super) fn frame<'frame, 'buffer>(
        &'frame mut self,
        scene: &'frame mut OutputScene,
        framebuffer: &'frame VkFramebuffer<'buffer>,
        space: FrameSpace,
    ) -> Result<VkFrame<'frame, 'buffer>, VkSmithayError>
    where
        'buffer: 'frame,
    {
        let size = framebuffer.size();
        if (size.w(), size.h()) != (space.output_size.w, space.output_size.h)
            || scene.size() != size
        {
            return Err(VkSmithayError::TargetSizeMismatch);
        }
        self.sweep_caches();
        self.user_drawn.clear();
        self.pending_waits.retain(|f| !f.is_signaled());
        let waits = self
            .pending_waits
            .iter()
            .map(SyncFile::try_clone)
            .collect::<Result<Vec<_>, _>>()
            .map_err(VkSmithayError::DupFence)?;
        let (context_id, filters) = (self.context_id.clone(), self.filters);
        let device = self.gpu().id();
        let encode = scene.encode_plan();
        let blue_noise = scene.blue_noise();
        let census = self.gpu().census().clone();
        let warp = scene.take_warp();
        let single_pass = scene.take_single_pass();
        // Smithay draws nothing under what is opaque, but an element that captures its backdrop
        // in its own draw (a user's shader) reads there too, and Smithay knows nothing of it.
        // The frame that repairs a stale scene clears all of it first, so that no such read
        // meets a stale pixel, which would fail every repair the same way.
        // So does a frame told to (`OutputScene::clear_first`).
        let told = scene.take_clear();
        let clear = !single_pass && (told || (scene.is_stale() && !scene.is_known()));
        let shown_cursor = scene
            .take_shown_cursor()
            .map(|region| space.capture_region(region))
            .filter(|region| !region.is_empty());
        scene.prepare_correction(&mut self.renderer)?;
        let parts = scene.frame_parts_mut();
        let mut recorder = match framebuffer.target() {
            Some(target) => self.renderer.frame(parts.buffer, parts.backdrops, target),
            None => self.renderer.offscreen_frame(parts.buffer, parts.backdrops),
        };
        if let Some(correction) = parts.correction {
            correction.apply(&mut recorder)?;
        }
        recorder.dither_scanout(blue_noise);
        recorder.allow_single_pass(single_pass);
        if clear {
            // Not told to the scene's `SceneFrame`, which checks what the frame itself draws.
            recorder.record(DrawOp::Clear {
                color: Premultiplied([0.0, 0.0, 0.0, 1.0]),
                at: vec![Rect::from_size(size)],
            });
        }
        for f in waits {
            recorder.wait_for(f);
        }
        if let Some(region) = shown_cursor {
            recorder.show_cursor(region);
        }
        if let Some(warp) = warp {
            recorder.post_process(warp);
        }
        if self.gpu_delay > 0 {
            recorder.delay(self.gpu_delay)?;
        }
        if let Some(users) = &self.user_pipelines {
            recorder.user_pipelines(&**users);
        }
        Ok(VkFrame::new(
            recorder,
            SceneFrame::begin(parts.history, size),
            &self.textures,
            &mut self.pending_waits,
            &mut self.user_drawn,
            device,
            space,
            context_id,
            filters,
            encode,
            warp.is_some(),
            FrameCaptures {
                changes: parts.changes,
                riding: parts.riding,
                images: &mut self.capture_images,
                census,
            },
        ))
    }

    /// Resolves `captures` for the next frame of `scene` (`CaptureView::ride`): a dmabuf
    /// as a render target of a cache (one whose users the app awaited, of its own), an shm
    /// buffer through its capture's own image.
    pub(super) fn ride_captures(&mut self, scene: &mut OutputScene, captures: Vec<CaptureEncode>) {
        let riding = self.resolve_captures(scene.size(), captures);
        scene.ride(riding);
    }

    pub(crate) fn supports_hdr_capture(&self, size: Size<i32, Framebuffer>) -> bool {
        self.renderer
            .supports_capture_image(size, koke_gpu::Fourcc::XRGB2101010)
    }

    /// Resolves `captures` of a source of `size` (see [`VkRenderer::ride_captures`]); those
    /// it cannot draw into are answered `Refused` and left out.
    fn resolve_captures(
        &mut self,
        size: Size<i32, Framebuffer>,
        captures: Vec<CaptureEncode>,
    ) -> Vec<capture::Riding> {
        let census = self.gpu().census().clone();
        let mut riding = Vec::with_capacity(captures.len());
        for encode in captures {
            let renderer = &self.renderer;
            let resolved = capture::resolve(
                encode,
                size,
                &mut self.capture_images,
                &census,
                |d, awaited| {
                    let cache = if awaited {
                        &mut self.awaited_targets
                    } else {
                        &mut self.dmabuf_targets
                    };
                    bind_capture_target(cache, &self.formats, renderer, &census, d, awaited)
                },
                |size, format| Ok(renderer.create_capture_image(size, fourcc_to_gpu(format))?),
            );
            riding.extend(resolved);
        }
        riding
    }

    /// Encodes `captures` of a window's layer (ADR-010's M4 addendum): from the layer
    /// `image` (its pending draw recorded in the same submission), each capture's pixel
    /// (0, 0) showing the image's texel `from`, every capture of `size`, as much of each as
    /// changed since its previous frame by `changes` (the window's history of changes in
    /// the captures' space), and answers them. Its point, or `None` if nothing was
    /// submitted (no capture could be drawn into, or nothing changed for them).
    pub(crate) fn capture_layer(
        &mut self,
        image: &OffscreenImage,
        from: koke_geom::Point<i32, Framebuffer>,
        size: Size<i32, Framebuffer>,
        changes: &crate::capture::CaptureHistory,
        captures: Vec<CaptureEncode>,
    ) -> Result<Option<koke_resource::retire::GpuPoint>, VkSmithayError> {
        let riding = self.resolve_captures(size, captures);
        if riding.is_empty() {
            return Ok(None);
        }
        let plans = capture::plan(changes, &riding, size);
        // A window's layer holds its decoded values, beyond SDR white for HDR content.
        let targets = capture::targets(&riding, &plans, None, None);
        if targets.is_empty() {
            capture::answer_unchanged(riding);
            return Ok(None);
        }
        let texture = match self.textures.resolve(image.texture()) {
            Ok(texture) => texture.clone(),
            Err(e) => {
                drop(targets);
                capture::abandon(riding, &mut self.capture_images);
                return Err(e);
            }
        };
        let encoded = match self.renderer.encode_offscreen(&texture, from, &targets) {
            Ok(encoded) => encoded,
            Err(e) => {
                drop(targets);
                capture::abandon(riding, &mut self.capture_images);
                return Err(e.into());
            }
        };
        drop(targets);
        let point = encoded.fence.point();
        let census = self.gpu().census().clone();
        capture::answer(
            riding,
            plans,
            encoded,
            changes.now(),
            true,
            &mut self.capture_images,
            &census,
        );
        Ok(Some(point))
    }

    /// Encodes the captures no frame of `scene` carried from the scene as it is
    /// (`CaptureView::capture_rest`); lets go of them, unanswered, if it does not hold the
    /// latest frame (it is unknown, or stale since a frame in a single pass).
    pub(super) fn capture_rest(
        &mut self,
        scene: &mut OutputScene,
    ) -> Result<Option<koke_resource::retire::GpuPoint>, VkSmithayError> {
        let known = scene.is_known() && !scene.is_stale();
        let size = scene.size();
        let source = scene.encode_plan();
        let hdr = source.pq().is_some();
        let (riding, buffer, changes) = scene.capture_only_parts_mut();
        if riding.is_empty() || !known {
            capture::abandon(riding, &mut self.capture_images);
            return Ok(None);
        }
        let plans = capture::plan(changes, &riding, size);
        let now = changes.now();
        let targets = capture::targets(&riding, &plans, buffer.cursor(), Some(source));
        if targets.is_empty() {
            capture::answer_unchanged(riding);
            return Ok(None);
        }
        let encoded = match self.renderer.encode_scene(buffer, &targets) {
            Ok(encoded) => encoded,
            Err(e) => {
                drop(targets);
                capture::abandon(riding, &mut self.capture_images);
                return Err(e.into());
            }
        };
        drop(targets);
        let point = encoded.fence.point();
        let census = self.gpu().census().clone();
        capture::answer(
            riding,
            plans,
            encoded,
            now,
            hdr,
            &mut self.capture_images,
            &census,
        );
        Ok(Some(point))
    }

    /// Lets go of the captures no frame of `scene` carried, unanswered
    /// (`CaptureView::abandon_rest`).
    pub(super) fn abandon_rest(&mut self, scene: &mut OutputScene) {
        let (riding, _, _) = scene.capture_only_parts_mut();
        capture::abandon(riding, &mut self.capture_images);
    }

    /// `region` of the dmabuf `d` (a bound render target), read back in its own `format`
    /// once the GPU has written it (`ExportMem`, testkit only). Blocks for the copy.
    #[cfg(feature = "testkit")]
    pub(super) fn read_back(
        &self,
        d: &Dmabuf,
        region: Rectangle<i32, Buffer>,
        format: DrmFourcc,
    ) -> Result<super::texture::VkMapping, VkSmithayError> {
        use koke_gpu::{ForeignUsage, Input, PxRect};
        use koke_render::RenderError;

        let bound = smithay::backend::allocator::Buffer::format(d);
        if format != bound.code {
            return Err(VkSmithayError::UnsupportedFormat {
                fourcc: format,
                modifier: bound.modifier,
            });
        }
        let rect = PxRect {
            x: region.loc.x,
            y: region.loc.y,
            width: u32::try_from(region.size.w).map_err(|_| VkSmithayError::InvalidSize)?,
            height: u32::try_from(region.size.h).map_err(|_| VkSmithayError::InvalidSize)?,
        };
        let gpu = self.gpu();
        let image = with_dmabuf_desc(d, |desc| {
            gpu.import_dmabuf(desc, ForeignUsage::RenderTarget)
        })
        .map_err(RenderError::from)?;
        let mut s = gpu.begin_submission().map_err(RenderError::from)?;
        let readback = s
            .copy_to_host(Input::Foreign(&image), rect)
            .map_err(RenderError::from)?;
        let fence = s.submit().map_err(RenderError::from)?;
        if !fence.wait_blocking(koke_gpu::testing::FENCE_WAIT)? {
            return Err(VkSmithayError::NotReadable);
        }
        let bytes = readback.bytes().ok_or(VkSmithayError::NotReadable)?;
        Ok(super::texture::VkMapping::new(
            region.size,
            format,
            bytes.to_vec(),
        ))
    }

    /// The koke-render texture of `t`, if this renderer issued it (tests only; frames
    /// resolve through the table).
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(super) fn resolve(&self, t: &VkTexture) -> Result<&koke_render::Texture, VkSmithayError> {
        self.textures.resolve(t)
    }

    /// `texture` kept in the table, with pixels of `format` whose rows are stored bottom-up
    /// if `y_invert`: its handle.
    fn keep(
        &mut self,
        texture: koke_render::Texture,
        format: DrmFourcc,
        y_invert: bool,
    ) -> VkTexture {
        let size = buffer_size_to_smithay(texture.size());
        let image = buffer_size_to_smithay(texture.sampled_size());
        let tracked = self.track(TEXTURES);
        let mip_chain = texture.mip_levels() > 1;
        self.textures
            .insert(texture, size, format, y_invert, tracked)
            .with_mip_chain(mip_chain)
            .with_image(image)
    }

    /// A census entry of this renderer's device under `key`.
    fn track(&self, key: CensusKey) -> Tracked {
        self.gpu().census().track(key)
    }
}

/// What a frame does with a client dmabuf whose import failed
/// ([`VkRenderer::dmabuf_texture`]).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum FailedImport {
    /// The frame fails: the device was lost, or the buffer is malformed.
    Fail,
    /// The buffer is drawn as the black stand-in, and imported again at its next commit: it
    /// ran out of a resource.
    Blank,
    /// The buffer is drawn as the black stand-in and remembered as unusable while it lives.
    BlankRemembered,
}

impl FailedImport {
    /// After a failure that is `fault`'s, on a device that is `lost` or not.
    fn of(fault: ImportFault, lost: bool) -> Self {
        match (fault, lost) {
            (_, true) | (ImportFault::Client, false) => Self::Fail,
            (ImportFault::Transient, false) => Self::Blank,
            (ImportFault::Unusable, false) => Self::BlankRemembered,
        }
    }

    /// Whether a snapshot's copy draws a buffer whose import failed so as black: one
    /// remembered as unusable, as every frame draws it. The copy is made once, so it leaves a
    /// buffer that ran out of a resource out (frames draw it black only until the surface's
    /// next commit, which a closing window does not make), as it leaves out a failure
    /// (judgment-log 141).
    fn copied_black(self) -> bool {
        self == Self::BlankRemembered
    }
}

/// The render target of the dmabuf `d` in `targets`: cached, or imported with `renderer` if
/// `formats` allow its format and modifier for rendering (an output's buffer or a capture's),
/// with its users awaited by the caller if `awaited` (`targets` holds only such imports or
/// only others).
fn bind_capture_target(
    targets: &mut ImportCache<RenderTarget>,
    formats: &RendererFormats,
    renderer: &koke_render::Renderer,
    census: &koke_resource::census::Census,
    d: &Dmabuf,
    awaited: bool,
) -> Result<RenderTarget, VkSmithayError> {
    if let Some(target) = targets.get(d) {
        return Ok(target.clone());
    }
    formats.check(FormatUse::Render, d)?;
    let target = with_dmabuf_desc(d, |desc| {
        if awaited {
            renderer.import_awaited_target(desc)
        } else {
            renderer.import_target(desc)
        }
    })?;
    targets.insert(d, target.clone(), census.track(TARGET_CACHE));
    Ok(target)
}

/// The iterations of koke-render's delay pipeline that take about `delay` of GPU time (at
/// the rate measured on the A770 in M1b G2), or an error past the largest delay of a frame.
fn delay_iterations(delay: Duration) -> Result<u32, RenderError> {
    let max = FrameRecorder::MAX_DELAY_ITERATIONS;
    let iterations =
        (delay.as_secs_f64() * 1000.0 * f64::from(FrameRecorder::DELAY_ITERATIONS_PER_MS)).round();
    if iterations > f64::from(max) {
        return Err(RenderError::DelayTooLong { max });
    }
    Ok(iterations as u32)
}

impl OutputViewSource<OutputScene> for VkRenderer {
    type Tex = VkTexture;
    type Err = VkSmithayError;
    type View<'a> = OutputRenderer<'a>;

    fn view<'a>(&'a mut self, scene: &'a mut OutputScene) -> OutputRenderer<'a> {
        OutputRenderer::new(self, scene)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use koke_render::{FrameRecorder, RenderError};

    use super::{FailedImport, delay_iterations};

    /// dog3: a frame fails only for a lost device or a malformed buffer; a buffer the
    /// renderer cannot use is drawn black and not imported again, one that ran out of a
    /// resource is drawn black and imported again at its next commit.
    #[test]
    fn a_failed_import_is_drawn_black_unless_the_device_is_lost() {
        use koke_gpu::ImportFault::{Client, Transient, Unusable};
        let cases = [
            ((Unusable, false), FailedImport::BlankRemembered),
            ((Transient, false), FailedImport::Blank),
            ((Client, false), FailedImport::Fail),
            ((Unusable, true), FailedImport::Fail),
            ((Transient, true), FailedImport::Fail),
        ];
        for ((fault, lost), after) in cases {
            assert_eq!(
                FailedImport::of(fault, lost),
                after,
                "{fault:?} lost={lost}"
            );
        }
    }

    /// Judgment-log 141 (F2 of the fixup's review): a snapshot's copy, which is made once,
    /// draws black only a buffer remembered as unusable, as every frame draws it; a buffer
    /// that ran out of a resource (which frames draw black only until the surface's next
    /// commit, one a closing window does not make) is left out of the copy, as a failure is.
    #[test]
    fn a_snapshots_copy_draws_black_only_a_buffer_remembered_as_unusable() {
        for (after, black) in [
            (FailedImport::BlankRemembered, true),
            (FailedImport::Blank, false),
            (FailedImport::Fail, false),
        ] {
            assert_eq!(after.copied_black(), black, "{after:?}");
        }
    }

    /// `--debug-gpu-delay MS` (1 to 40 ms) at G2's rate: 40 ms is the largest delay of a
    /// frame; more is an error.
    #[test]
    fn a_gpu_delay_is_its_milliseconds_at_the_measured_rate() {
        let per_ms = FrameRecorder::DELAY_ITERATIONS_PER_MS;
        assert_eq!(delay_iterations(Duration::ZERO).ok(), Some(0));
        assert_eq!(
            delay_iterations(Duration::from_millis(1)).ok(),
            Some(per_ms)
        );
        assert_eq!(
            delay_iterations(Duration::from_millis(25)).ok(),
            Some(25 * per_ms)
        );
        assert_eq!(
            delay_iterations(Duration::from_millis(40)).ok(),
            Some(FrameRecorder::MAX_DELAY_ITERATIONS)
        );
        assert!(matches!(
            delay_iterations(Duration::from_millis(41)),
            Err(RenderError::DelayTooLong { .. })
        ));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The renderer: its pipelines, scene and target creation, textures and uploads, and the
//! offscreen images of its generation (layers and snapshots) with their pending draws.

use koke_geom::{Buffer, Framebuffer, Rect, Size};
use koke_gpu::{
    ContractError, DmabufDesc, ForeignUsage, FormatTable, Fourcc, GpuDevice, GpuError, Image,
    ImageDesc, ImageFormat, ImageUsage, ImportError, MemoryCategory, Modifier, Pipeline,
    PipelineDesc, RenderFence, Submission, SubmitError, UploadStaging,
};
use koke_resource::pool::{PoolError, TrimReason};
use koke_resource::retire::GpuPoint;
use koke_time::MonoTime;

use crate::backdrop::Backdrops;
use crate::correction::CorrectedPipelines;
use crate::encode::CaptureImage;
use crate::frame::{FrameRecorder, record_offscreen};
use crate::offscreen::{OffscreenDraw, PendingOffscreen, Phase};
use crate::ops::{ColorPaths, DrawOp};
use crate::pass_times::{ColorPathLog, FrameTimes, Pass};
use crate::plan::{BlendBase, BlendPass, PipelineKind};
use crate::pool::{
    OffscreenDesc, OffscreenImages, OffscreenKind, OffscreenPool, OffscreenStats, OffscreenUse,
};
use crate::scene::{EncodeFormat, RenderTarget, SceneBuffer};
use crate::texture::{FillMark, ShmFormat, Texture};
use crate::upload::PendingUploads;
use crate::user_pipelines::UserPipelines;

/// Renders frames on one device. Holds every pipeline (created at start-up, but for a corrected
/// target's), the uploads
/// and layer draws waiting for the next submission, and the pool of offscreen images: all
/// of them belong to this renderer's generation and go with it (ADR-005's M4 addendum).
#[derive(Debug)]
pub struct Renderer {
    gpu: GpuDevice,
    pipelines: Pipelines,
    uploads: PendingUploads,
    offscreen: PendingOffscreen<Texture>,
    /// The UI fills queued for the next frame's submission (G6).
    pub(crate) fills: crate::user_fill::PendingFills<Texture>,
    pool: OffscreenPool<OffscreenImages>,
    color_paths: ColorPathLog,
    /// The pipelines of users' shaders, built off the main thread (m7-plan 4.7).
    user_pipelines: UserPipelines,
}

/// The pipelines of the renderer: the scene pipelines draw into the FP16 scene (and the
/// FP16 backdrops), the encode pipelines into targets of each layout.
#[derive(Debug)]
struct Pipelines {
    clear: Pipeline,
    solid: Pipeline,
    texture_replace: Pipeline,
    texture_over: Pipeline,
    invert: Pipeline,
    delay: Pipeline,
    plane: Pipeline,
    crossfade: Pipeline,
    sdf: Pipeline,
    mesh: Pipeline,
    texture_color_replace: Pipeline,
    texture_color_over: Pipeline,
    plane_color: Pipeline,
    crossfade_adapt: Pipeline,
    mesh_adapt: Pipeline,
    encode_bgra: Pipeline,
    encode_rgba: Pipeline,
    encode_a2r10g10b10: Pipeline,
    encode_a2b10g10r10: Pipeline,
    /// The Aero paints' (M6): a blur's halving, a glass's draw (on a mesh too), a gradient's or
    /// image's fill.
    blur_down: Pipeline,
    glass_over: Pipeline,
    glass_replace: Pipeline,
    mesh_glass: Pipeline,
    gradient_fill: Pipeline,
    image_fill: Pipeline,
    sky: Pipeline,
    /// The blend modes' pipelines, by [`BlendBase::ALL`] and [`BlendPass::ALL`].
    blended: Vec<[Pipeline; 4]>,
    /// The SDF pipeline on each encode format, for the frame's scanout shapes
    /// ([`FrameRecorder::draw_on_scanout`](crate::FrameRecorder::draw_on_scanout)), in the
    /// order of [`EncodeFormat::ALL`].
    scanout_sdf: [Pipeline; 4],
    /// As `scanout_sdf`, the pipeline of the frame's scanout textures.
    scanout_texture: [Pipeline; 4],
    /// The pipelines of the corrected targets (ADR-048).
    corrected: CorrectedPipelines,
}

impl Renderer {
    /// The budget of the offscreen pool until [`Renderer::set_offscreen_budget`] sets
    /// another: 1 GiB (ADR-005's M4 addendum, 1: the configured budget, at most a quarter
    /// of the device-local heap's budget).
    pub const OFFSCREEN_BUDGET: u64 = 1 << 30;

    /// Creates the pipelines on `gpu`.
    pub fn new(gpu: &GpuDevice) -> Result<Self, RenderError> {
        let create = |kind, target| create_pipeline(gpu, kind, target);
        let scene = ImageFormat::Rgba16Float;
        let encode = |layout: EncodeFormat| create(PipelineKind::Encode, layout.image_format());
        let pipelines = Pipelines {
            clear: create(PipelineKind::Clear, scene)?,
            solid: create(PipelineKind::Solid, scene)?,
            texture_replace: create(PipelineKind::TextureReplace, scene)?,
            texture_over: create(PipelineKind::TextureOver, scene)?,
            invert: create(PipelineKind::Invert, scene)?,
            delay: create(PipelineKind::Delay, scene)?,
            plane: create(PipelineKind::Plane, scene)?,
            crossfade: create(PipelineKind::Crossfade, scene)?,
            sdf: create(PipelineKind::Sdf, scene)?,
            mesh: create(PipelineKind::Mesh, scene)?,
            texture_color_replace: create(PipelineKind::TextureColorReplace, scene)?,
            texture_color_over: create(PipelineKind::TextureColorOver, scene)?,
            plane_color: create(PipelineKind::PlaneColor, scene)?,
            crossfade_adapt: create(PipelineKind::CrossfadeAdapt, scene)?,
            mesh_adapt: create(PipelineKind::MeshAdapt, scene)?,
            encode_bgra: encode(EncodeFormat::Bgra8)?,
            encode_rgba: encode(EncodeFormat::Rgba8)?,
            encode_a2r10g10b10: encode(EncodeFormat::A2r10g10b10)?,
            encode_a2b10g10r10: encode(EncodeFormat::A2b10g10r10)?,
            blur_down: create(PipelineKind::BlurDown, scene)?,
            glass_over: create(PipelineKind::GlassOver, scene)?,
            glass_replace: create(PipelineKind::GlassReplace, scene)?,
            mesh_glass: create(PipelineKind::MeshGlass, scene)?,
            gradient_fill: create(PipelineKind::GradientFill, scene)?,
            image_fill: create(PipelineKind::ImageFill, scene)?,
            sky: create(PipelineKind::Sky, scene)?,
            scanout_sdf: {
                let [a, b, c, d] =
                    EncodeFormat::ALL.map(|f| create(PipelineKind::Sdf, f.image_format()));
                [a?, b?, c?, d?]
            },
            scanout_texture: {
                let [a, b, c, d] = EncodeFormat::ALL
                    .map(|f| create(PipelineKind::ScanoutTexture, f.image_format()));
                [a?, b?, c?, d?]
            },
            blended: BlendBase::ALL
                .into_iter()
                .map(|base| {
                    let [a, b, c, d] = BlendPass::ALL
                        .map(|pass| create(PipelineKind::Blended { base, pass }, scene));
                    Ok::<_, GpuError>([a?, b?, c?, d?])
                })
                .collect::<Result<_, _>>()?,
            corrected: CorrectedPipelines::default(),
        };
        Ok(Self {
            gpu: gpu.clone(),
            pipelines,
            uploads: PendingUploads::default(),
            offscreen: PendingOffscreen::default(),
            fills: crate::user_fill::PendingFills::default(),
            pool: OffscreenPool::new(OffscreenImages::new(gpu.clone()), Self::OFFSCREEN_BUDGET),
            color_paths: ColorPathLog::default(),
            user_pipelines: UserPipelines::new(gpu.clone()),
        })
    }

    /// The device.
    pub fn gpu(&self) -> &GpuDevice {
        &self.gpu
    }

    /// The pipelines of users' shaders of this generation (m7-plan 4.7): looked up by the
    /// draws, asked for and taken over by the app, built by a worker thread. A device
    /// rebuild drops them with the renderer.
    pub fn user_pipelines(&self) -> &UserPipelines {
        &self.user_pipelines
    }

    /// [`Renderer::user_pipelines`], to ask for and take over pipelines.
    pub fn user_pipelines_mut(&mut self) -> &mut UserPipelines {
        &mut self.user_pipelines
    }

    /// The GPU time of each pass of the frame submitted as `point` (its fence's point;
    /// m3-plan Z3), with the color paths its draws took (m5b-plan E3). Never blocks:
    /// [`FrameTimes::Pending`] while the frame runs, and [`FrameTimes::Unknown`] on a device
    /// whose queue writes no timestamps or once the device no longer keeps the frame's times
    /// (a few frames per output after it completed).
    pub fn frame_times(&self, point: GpuPoint) -> FrameTimes {
        FrameTimes::of(self.gpu.submission_times(point), self.color_paths.of(point))
    }

    /// The submission of `submitted`, if the queue took it, took the color paths `paths`.
    pub(crate) fn note_color_paths(
        &mut self,
        submitted: &Result<RenderFence, SubmitError>,
        paths: ColorPaths,
    ) {
        if let Ok(fence) = submitted {
            self.color_paths.submitted(fence.point(), paths);
        }
    }

    /// Creates an FP16 scene buffer (census category SceneBuffer).
    pub fn create_scene(&self, size: Size<i32, Framebuffer>) -> Result<SceneBuffer, RenderError> {
        if size.is_empty() {
            return Err(RenderError::EmptyTarget);
        }
        let image = self.gpu.create_image(&ImageDesc {
            width: size.w().unsigned_abs(),
            height: size.h().unsigned_abs(),
            format: ImageFormat::Rgba16Float,
            usage: ImageUsage {
                sampled: true,
                render_target: true,
                upload_dst: false,
                copy_src: false,
            },
            opaque: false,
            category: MemoryCategory::SceneBuffer,
            mip_levels: 1,
        })?;
        Ok(SceneBuffer::new(image, size))
    }

    /// Creates the image of a backdrop of `size`: FP16, drawn into by an effect pass and
    /// sampled by backdrop draws (census category EffectCache).
    pub(crate) fn create_backdrop(&self, size: Size<i32, Framebuffer>) -> Result<Image, GpuError> {
        self.gpu.create_image(&ImageDesc {
            width: size.w().unsigned_abs(),
            height: size.h().unsigned_abs(),
            format: ImageFormat::Rgba16Float,
            usage: ImageUsage {
                sampled: true,
                render_target: true,
                upload_dst: false,
                copy_src: false,
            },
            opaque: false,
            category: MemoryCategory::EffectCache,
            mip_levels: 1,
        })
    }

    /// Creates the cursor tile of a scene, of `size`: FP16, drawn into by the cursor pass and
    /// read by the encode (census category CompositorTexture: the compositor's own image of
    /// its cursor, which follows the cursor of the moment as its images do).
    pub(crate) fn create_cursor_tile(
        &self,
        size: Size<i32, Framebuffer>,
    ) -> Result<Image, GpuError> {
        self.gpu.create_image(&ImageDesc {
            width: size.w().unsigned_abs(),
            height: size.h().unsigned_abs(),
            format: ImageFormat::Rgba16Float,
            usage: ImageUsage {
                sampled: true,
                render_target: true,
                upload_dst: false,
                copy_src: false,
            },
            opaque: false,
            category: MemoryCategory::CompositorTexture,
            mip_levels: 1,
        })
    }

    /// Checks whether the device can render and read back this capture layout.
    pub fn supports_capture_image(&self, size: Size<i32, Framebuffer>, format: Fourcc) -> bool {
        Self::capture_desc(size, format).is_ok_and(|(desc, _)| self.gpu.image_bytes(&desc).is_ok())
    }

    /// Creates a packed RGB image to encode captures into and read back.
    pub fn create_capture_image(
        &self,
        size: Size<i32, Framebuffer>,
        format: Fourcc,
    ) -> Result<CaptureImage, RenderError> {
        let (desc, encode_format) = Self::capture_desc(size, format)?;
        let image = self.gpu.create_image(&desc)?;
        Ok(CaptureImage::new(image, size, format, encode_format))
    }

    fn capture_desc(
        size: Size<i32, Framebuffer>,
        format: Fourcc,
    ) -> Result<(ImageDesc, EncodeFormat), RenderError> {
        if size.is_empty() {
            return Err(RenderError::EmptyTarget);
        }
        let encode_format = EncodeFormat::of(format)
            .filter(|f| f.color_bits() == 8 || format == Fourcc::XRGB2101010)
            .ok_or(ImportError::UnsupportedModifier {
                format,
                modifier: Modifier::LINEAR,
            })?;
        let desc = ImageDesc {
            width: size.w().unsigned_abs(),
            height: size.h().unsigned_abs(),
            format: encode_format.image_format(),
            usage: ImageUsage {
                sampled: false,
                render_target: true,
                upload_dst: false,
                copy_src: true,
            },
            opaque: FormatTable::is_opaque(format),
            category: MemoryCategory::CaptureBuffer,
            mip_levels: 1,
        };
        Ok((desc, encode_format))
    }

    /// An offscreen image for `kind` of at least `size`: its size class (each edge rounded
    /// up to a multiple of 64 pixels, of 256 above 1024), FP16, premultiplied, sampled by
    /// frames as a texture and drawn whole by offscreen passes. The idle image of the pool
    /// of that class that came back last if there is one, a new one otherwise (census
    /// category Layer or Snapshot). Its pixels are undefined until a draw of it is
    /// recorded. Refused past the pool's budget ([`RenderError::OverBudget`]; the caller
    /// falls back to a simpler form of its effect). Give it back with
    /// [`Renderer::return_offscreen`] (or drop it: it then goes back at the next
    /// [`Renderer::maintain_offscreen`]).
    pub fn lease_offscreen(
        &mut self,
        kind: OffscreenKind,
        size: Size<i32, Buffer>,
    ) -> Result<Texture, RenderError> {
        if size.is_empty() {
            return Err(RenderError::EmptyTarget);
        }
        let (width, height) = (size.w().unsigned_abs(), size.h().unsigned_abs());
        self.pool
            .lease(width, height, OffscreenDesc::of(kind), kind)
            .map_err(|e| match e {
                PoolError::BadSize { .. } => RenderError::Gpu(
                    ContractError::OutOfBounds {
                        what: "offscreen image size",
                    }
                    .into(),
                ),
                PoolError::OverBudget {
                    needed,
                    budget,
                    in_use,
                } => RenderError::OverBudget {
                    needed,
                    budget,
                    in_use,
                },
                PoolError::Allocator(e) => RenderError::Gpu(e),
            })
    }

    /// Takes back an offscreen image whose lessee is done with it (census category
    /// PoolReturning): it becomes idle, for reuse, once nothing else holds it (a pending
    /// draw, a frame) and its last use has completed ([`Renderer::maintain_offscreen`]). A
    /// texture that is no offscreen image of this renderer is dropped.
    pub fn return_offscreen(&mut self, texture: Texture) {
        self.pool.give_back(texture);
    }

    /// The pool's maintenance at `now`: the images given back (or dropped) that nothing
    /// holds go back to the pool, those whose last use completed become idle (census
    /// category PoolIdle), and images idle for two seconds are let go, then idle images
    /// oldest first while over the budget ([`Renderer::set_offscreen_budget`]).
    pub fn maintain_offscreen(&mut self, now: MonoTime) -> Result<(), GpuError> {
        let completed = self.gpu.completed()?;
        self.pool.maintain(now, completed);
        Ok(())
    }

    /// Lets go of the pool's idle images at once, and of the returning ones once their last
    /// use completes, for `reason` (all outputs off, a VT switch away, a hidden output,
    /// suspend, memory pressure).
    pub fn trim_offscreen(&mut self, reason: TrimReason) {
        self.pool.trim(reason);
    }

    /// Sets the offscreen pool's budget in bytes of memory (leased, returning and idle
    /// images at their real size); idle images are let go oldest first to come within it.
    /// Leased and returning images stay: until they come back (at a later
    /// [`Renderer::maintain_offscreen`]) the pool keeps no idle image and refuses leases.
    pub fn set_offscreen_budget(&mut self, bytes: u64) {
        self.pool.set_budget(bytes);
    }

    /// How many offscreen images the pool holds that are not leased.
    pub fn offscreen_stats(&self) -> OffscreenStats {
        self.pool.stats()
    }

    /// The offscreen pool's bytes in use (its images leased, and those returning: given back,
    /// held or waiting for their last use) and its budget: what a new lease must fit beside,
    /// idle images being let go to make room.
    pub fn offscreen_use(&self) -> OffscreenUse {
        self.pool.usage()
    }

    /// How many returned images the pool's maintenances took in (made idle, or let go after
    /// a trim) since the last call: the room that came back, whatever new returns came
    /// meanwhile.
    pub fn take_offscreen_returned(&mut self) -> usize {
        self.pool.take_returned()
    }

    /// Queues the fill of `target` (an offscreen image: a decoration node's cache) by the
    /// user's UI fill `draw` for the next frame's submission (G6; not a capture-only encode's
    /// nor [`Renderer::flush_uploads`]'), recorded after its uploads and before its layer
    /// draws (which may sample it), binding 1 reading the transparent image. Replaces a fill
    /// of `target` queued before. A frame whose common budget refuses it, or whose user
    /// pipelines do not hold its pipeline, leaves it queued for the next one, the target
    /// keeping its content (one that never had any is cleared to transparent). Refused: a
    /// texture that is not an offscreen image (`MissingUsage`).
    pub fn queue_user_fill(
        &mut self,
        target: &Texture,
        draw: crate::UserFillDraw,
    ) -> Result<(), RenderError> {
        if !target.is_offscreen() {
            return Err(GpuError::from(ContractError::MissingUsage {
                needed: "render_target (an offscreen image)",
            })
            .into());
        }
        self.fills.queue(target, draw);
        Ok(())
    }

    /// Whether a fill of `target` waits for a frame ([`Renderer::queue_user_fill`]).
    pub fn is_user_fill_pending(&self, target: &Texture) -> bool {
        self.fills.is_pending(target)
    }

    /// Takes back the queued fill of `target`: false if none was.
    pub fn cancel_user_fill(&mut self, target: &Texture) -> bool {
        self.fills.cancel(target)
    }

    /// Queues the whole redraw of the offscreen image `layer` by `ops` (in its own
    /// coordinates) for the next submission, whichever it is (a frame, a capture-only
    /// encode, [`Renderer::flush_uploads`]): recorded after that submission's uploads and
    /// before its other passes, cleared to transparent first, every operation drawn with
    /// its own damage (no output's damage or occlusion), after the pending draws of the
    /// images it samples. Replaces a pending draw of the same image. Refused: a texture
    /// that is not an offscreen image, and ops that sample `layer` itself (directly or
    /// through the pending draws they sample). A submission that cannot record it, or a
    /// pending draw of an image it samples, drops it (see [`OffscreenDraw`]). Its user draws
    /// ([`DrawOp::User`]) draw their shaders when a frame's submission records it, within
    /// that frame's common budget and with its lookup ([`FrameRecorder::user_pipelines`];
    /// binding 1 the transparent image where it reads a backdrop); else their fallbacks.
    ///
    /// [`FrameRecorder::user_pipelines`]: crate::FrameRecorder::user_pipelines
    pub fn draw_layer(
        &mut self,
        layer: &Texture,
        ops: Vec<DrawOp<Texture>>,
    ) -> Result<OffscreenDraw, RenderError> {
        self.offscreen.queue(layer, ops, Phase::Layer)
    }

    /// Queues the whole redraw of the offscreen image `snapshot` by `ops` (in its own
    /// coordinates) for the next submission, as [`Renderer::draw_layer`] does, but recorded
    /// first in that submission, before its uploads (ADR-014's M4 addendum, 4): it copies
    /// the textures as the submissions so far left them, before the same submission's
    /// uploads change them (ADR-003's M4 addendum, 4). The operations that sample a texture
    /// without contents ([`Texture::has_contents`]: one whose first upload is still pending)
    /// are left out: there are no earlier pixels to keep. Refused, besides as
    /// [`Renderer::draw_layer`] refuses: ops that sample an offscreen image
    /// ([`RenderError::SnapshotOfOffscreen`]; a snapshot copies a surface's textures, never
    /// a layer, which the same submission may draw only after it).
    pub fn draw_snapshot(
        &mut self,
        snapshot: &Texture,
        ops: Vec<DrawOp<Texture>>,
    ) -> Result<OffscreenDraw, RenderError> {
        if ops
            .iter()
            .any(|op| op.textures().any(Texture::is_offscreen))
        {
            return Err(RenderError::SnapshotOfOffscreen);
        }
        let ops = ops
            .into_iter()
            .filter(|op| op.textures().all(Texture::has_contents))
            .collect();
        self.offscreen.queue(snapshot, ops, Phase::Snapshot)
    }

    /// Queues the whole redraw of the thumbnail `thumbnail` (an image leased as
    /// [`OffscreenKind::Thumbnail`]) by `ops` for the next submission, as
    /// [`Renderer::draw_layer`] does, but recorded after that submission's layer draws (`ops`
    /// may sample layers drawn in it), and followed by the fill of the image's mip chain from
    /// its first level ([`Pass::MipGen`]): the scene samples it small with
    /// [`Filter::LinearMipmap`](crate::ops::Filter::LinearMipmap) (m4-plan E9, E13). Refused,
    /// besides as [`Renderer::draw_layer`] refuses: an image that is no thumbnail
    /// (`MissingUsage`: it has no mip chain to fill).
    pub fn draw_thumbnail(
        &mut self,
        thumbnail: &Texture,
        ops: Vec<DrawOp<Texture>>,
    ) -> Result<OffscreenDraw, RenderError> {
        if thumbnail.mip_levels() < 2 {
            return Err(RenderError::Gpu(
                ContractError::MissingUsage {
                    needed: "a mip chain (an offscreen image leased as a thumbnail)",
                }
                .into(),
            ));
        }
        self.offscreen.queue(thumbnail, ops, Phase::Thumbnail)
    }

    /// Cancels the pending draw `draw` (no submission will record it): false if it is not
    /// pending. The pending draws that sample its image, directly or through others, are
    /// dropped ([`Renderer::take_dropped_draws`]).
    pub fn cancel_draw(&mut self, draw: OffscreenDraw) -> bool {
        self.offscreen.cancel(draw)
    }

    /// Cancels every pending draw (no submission will record them).
    pub fn cancel_draws(&mut self) {
        self.offscreen.cancel_all();
    }

    /// Cancels every pending snapshot draw (no submission will record them: the session
    /// locked, m4-plan 4.8), and returns them. The pending layer draws stay, but for those
    /// that sample a snapshot's image, directly or through others, which are dropped
    /// ([`Renderer::take_dropped_draws`]).
    pub fn cancel_snapshots(&mut self) -> Vec<OffscreenDraw> {
        self.offscreen.cancel_phase(Phase::Snapshot)
    }

    /// True while no submission has recorded `draw` and it was not replaced, cancelled or
    /// dropped (a submission could not record it or an image it samples). Once false, the
    /// submissions so far recorded it, unless [`Renderer::take_dropped_draws`] tells it.
    pub fn is_draw_pending(&self, draw: OffscreenDraw) -> bool {
        self.offscreen.is_pending(draw)
    }

    /// The pending draw of `image` (a layer or a snapshot), if there is one.
    pub fn pending_draw(&self, image: &Texture) -> Option<OffscreenDraw> {
        self.offscreen.pending_draw_of(image)
    }

    /// True if a submission that samples the offscreen image `image` shows something drawn
    /// there: a draw of it recorded since its lease, or one pending.
    pub(crate) fn shows_contents(&self, image: &Texture) -> bool {
        self.offscreen.shows_contents(image)
    }

    /// The draws dropped since the last call (a submission could not record them, or an
    /// image they sample, or that image's draw was cancelled), each told once: their images
    /// hold no new contents, so their owners draw them again or give them up.
    pub fn take_dropped_draws(&mut self) -> Vec<OffscreenDraw> {
        self.offscreen.take_dropped()
    }

    /// Imports a dmabuf to encode frames into.
    pub fn import_target(&self, d: &DmabufDesc<'_>) -> Result<RenderTarget, RenderError> {
        let unsupported = ImportError::UnsupportedModifier {
            format: d.format,
            modifier: d.modifier,
        };
        if EncodeFormat::of(d.format).is_none() {
            return Err(unsupported.into());
        }
        let size = import_size(d)?;
        let image = self.gpu.import_dmabuf(d, ForeignUsage::RenderTarget)?;
        RenderTarget::new(image, size).ok_or(unsupported.into())
    }

    /// Imports a display GPU slot, staging LINEAR output when necessary.
    pub fn import_scanout(&self, d: &DmabufDesc<'_>) -> Result<RenderTarget, RenderError> {
        let size = import_size(d)?;
        let image = self.gpu.import_scanout(d)?;
        RenderTarget::new(image, size).ok_or_else(|| {
            ImportError::UnsupportedModifier {
                format: d.format,
                modifier: d.modifier,
            }
            .into()
        })
    }

    /// Imports a client dmabuf to render to whose pending readers and writers the caller
    /// waits for before every frame that writes it (a buffer a client handed to a capture
    /// frame, drawn only once it is idle): frames do not wait for them on the GPU
    /// ([`GpuDevice::import_awaited_target`]). A user that the caller did not wait for
    /// reads or keeps partly written pixels.
    pub fn import_awaited_target(&self, d: &DmabufDesc<'_>) -> Result<RenderTarget, RenderError> {
        let unsupported = ImportError::UnsupportedModifier {
            format: d.format,
            modifier: d.modifier,
        };
        if EncodeFormat::of(d.format).is_none() {
            return Err(unsupported.into());
        }
        let size = import_size(d)?;
        let image = self.gpu.import_awaited_target(d)?;
        RenderTarget::new(image, size).ok_or(unsupported.into())
    }

    /// Imports a client dmabuf to sample. Every frame that samples it waits on the GPU for
    /// the buffer's pending writers (its implicit write fences).
    pub fn import_texture(&self, d: &DmabufDesc<'_>) -> Result<Texture, RenderError> {
        let size = import_size(d)?;
        let image = self.gpu.import_dmabuf(d, ForeignUsage::Sampled)?;
        Ok(Texture::imported(image, size))
    }

    /// Imports a client dmabuf to sample whose pending writers the caller has already
    /// waited for, as a compositor that applies a commit only once its buffer is ready
    /// does (the client then must not write it until it is released): frames do not wait
    /// for them on the GPU. A writer that the
    /// caller did not wait for makes a frame sample partly written pixels
    /// ([`GpuDevice::import_awaited_dmabuf`]).
    pub fn import_awaited_texture(&self, d: &DmabufDesc<'_>) -> Result<Texture, RenderError> {
        let size = import_size(d)?;
        let image = self.gpu.import_awaited_dmabuf(d)?;
        Ok(Texture::imported(image, size))
    }

    /// Creates a texture from pixels of a client (an shm buffer; census category
    /// ShmTexture). The pixels are copied to staging memory now; the GPU copy is recorded at
    /// the start of the next submission.
    pub fn texture_from_pixels(
        &mut self,
        f: ShmFormat,
        size: Size<i32, Buffer>,
        stride: u32,
        bytes: &[u8],
    ) -> Result<Texture, RenderError> {
        let category = MemoryCategory::ShmTexture;
        let desc = upload_desc(f.image_format(), f.is_opaque(), size, category);
        self.upload_texture(&desc, f, size, stride, bytes)
    }

    /// Creates a texture from the compositor's own pixels (a cursor or an overlay; census
    /// category CompositorTexture), like [`Renderer::texture_from_pixels`].
    pub fn compositor_texture(
        &mut self,
        f: ShmFormat,
        size: Size<i32, Buffer>,
        stride: u32,
        bytes: &[u8],
    ) -> Result<Texture, RenderError> {
        let category = MemoryCategory::CompositorTexture;
        let desc = upload_desc(f.image_format(), f.is_opaque(), size, category);
        self.compositor_image(&desc, f, size, stride, bytes)
    }

    /// Creates a texture for the compositor's own pixels of `f` (census category
    /// CompositorTexture) that [`Renderer::update_texture`] gives it a part at a time, over as
    /// many submissions as the caller likes. A draw that samples a part before its pixels were
    /// submitted shows anything there.
    pub fn compositor_texture_to_fill(
        &mut self,
        f: ShmFormat,
        size: Size<i32, Buffer>,
    ) -> Result<Texture, RenderError> {
        let category = MemoryCategory::CompositorTexture;
        let desc = upload_desc(f.image_format(), f.is_opaque(), size, category);
        Ok(Texture::uploaded(self.gpu.create_image(&desc)?, f, size))
    }

    /// Creates a texture from a coverage of the compositor's own (a text shadow's mask), one
    /// byte a pixel, `stride` bytes a row: draws sample each as white premultiplied by it.
    /// Otherwise like [`Renderer::compositor_texture`], of a quarter of its memory.
    pub fn compositor_mask(
        &mut self,
        size: Size<i32, Buffer>,
        stride: u32,
        coverage: &[u8],
    ) -> Result<Texture, RenderError> {
        let category = MemoryCategory::CompositorTexture;
        let desc = upload_desc(ImageFormat::R8Unorm, false, size, category);
        // The format of the pixels that draws sample.
        self.compositor_image(&desc, ShmFormat::Abgr8888, size, stride, coverage)
    }

    /// Creates a table of the compositor's own of 16-bit RGBA code values, eight bytes a texel,
    /// its rows packed, that a shader reads texel by texel. Otherwise like
    /// [`Renderer::compositor_texture`].
    pub(crate) fn code_value_table(
        &mut self,
        size: Size<i32, Buffer>,
        texels: &[u8],
    ) -> Result<Texture, RenderError> {
        let category = MemoryCategory::CompositorTexture;
        let desc = upload_desc(ImageFormat::Rgba16Unorm, false, size, category);
        let stride = size.w().unsigned_abs() * 8;
        self.compositor_image(&desc, ShmFormat::Abgr8888, size, stride, texels)
    }

    /// Makes the pipelines that write a corrected target of `format`, unless they are there.
    pub(crate) fn prepare_correction(&mut self, format: EncodeFormat) -> Result<(), RenderError> {
        let gpu = &self.gpu;
        let create = |kind| create_pipeline(gpu, kind, format.image_format());
        Ok(self.pipelines.corrected.prepare(format, create)?)
    }

    /// Creates a texture of a client (census category ShmTexture) whose pixels `fill` copies
    /// from its source (an shm pool) straight into staging memory, row by row
    /// ([`UploadStaging::rows`]; every row). The GPU copy is recorded at the start of the
    /// next submission. If `fill` fails, no texture is made and its error is returned.
    pub fn texture_filled_by<E: From<RenderError>>(
        &mut self,
        f: ShmFormat,
        size: Size<i32, Buffer>,
        fill: impl FnOnce(&mut UploadStaging) -> Result<(), E>,
    ) -> Result<Texture, E> {
        let category = MemoryCategory::ShmTexture;
        let desc = upload_desc(f.image_format(), f.is_opaque(), size, category);
        let image = self
            .gpu
            .create_image(&desc)
            .map_err(|e| E::from(e.into()))?;
        let texture = Texture::uploaded(image, f, size);
        self.uploads.stage_filled(
            &self.gpu,
            upload_dst(&texture).map_err(E::from)?,
            &[Rect::from_size(size)],
            fill,
        )?;
        Ok(texture)
    }

    /// A texture of the compositor's own `bytes`, sampled as pixels of `f`: the host fills
    /// the image if that suits the device, or else an upload does.
    fn compositor_image(
        &mut self,
        desc: &ImageDesc,
        f: ShmFormat,
        size: Size<i32, Buffer>,
        stride: u32,
        bytes: &[u8],
    ) -> Result<Texture, RenderError> {
        let Some(image) = self.gpu.image_from_pixels(desc, bytes, stride) else {
            return self.upload_texture(desc, f, size, stride, bytes);
        };
        let texture = Texture::uploaded(image, f, size);
        texture.mark_filled();
        Ok(texture)
    }

    /// A texture, sampled as pixels of `f`, whose pixels are staged for the next submission.
    fn upload_texture(
        &mut self,
        desc: &ImageDesc,
        f: ShmFormat,
        size: Size<i32, Buffer>,
        stride: u32,
        bytes: &[u8],
    ) -> Result<Texture, RenderError> {
        let texture = Texture::uploaded(self.gpu.create_image(desc)?, f, size);
        self.uploads.stage(
            &self.gpu,
            upload_dst(&texture)?,
            &[Rect::from_size(size)],
            stride,
            bytes,
        )?;
        Ok(texture)
    }

    /// Updates the `damage` rectangles of `t` from pixels, like [`Renderer::texture_from_pixels`].
    /// The rectangles may overlap. Damage of many pieces may update its whole bounding
    /// rectangle instead, so `bytes` hold the texture's pixels there too. An error for an
    /// imported dmabuf texture.
    pub fn update_texture(
        &mut self,
        t: &Texture,
        damage: &[Rect<i32, Buffer>],
        stride: u32,
        bytes: &[u8],
    ) -> Result<(), RenderError> {
        Ok(self
            .uploads
            .stage(&self.gpu, upload_dst(t)?, damage, stride, bytes)?)
    }

    /// As [`Renderer::update_texture`], with pixels that `fill` copies from its source
    /// straight into staging memory, row by row, like [`Renderer::texture_filled_by`]. The
    /// rows are those of the damage staged as disjoint rectangles (or of its bounding
    /// rectangle, for damage of many pieces). If `fill` fails, nothing is staged and its
    /// error is returned.
    pub fn update_texture_filled_by<E: From<RenderError>>(
        &mut self,
        t: &Texture,
        damage: &[Rect<i32, Buffer>],
        fill: impl FnOnce(&mut UploadStaging) -> Result<(), E>,
    ) -> Result<(), E> {
        self.uploads
            .stage_filled(&self.gpu, upload_dst(t).map_err(E::from)?, damage, fill)
    }

    /// Starts recording a frame that draws on `scene` and encodes into `target`. `backdrops`
    /// are the backdrops of the same output: the frame captures into them and draws them.
    pub fn frame<'a>(
        &'a mut self,
        scene: &'a mut SceneBuffer,
        backdrops: &'a mut Backdrops,
        target: &'a RenderTarget,
    ) -> FrameRecorder<'a> {
        FrameRecorder::new(self, scene, backdrops, Some(target))
    }

    /// Starts recording a frame that draws on `scene`, an offscreen scene that no output
    /// shows (a window's capture; ADR-010 decision 5): it encodes into the captures of
    /// [`FrameRecorder::finish_with`] only.
    pub fn offscreen_frame<'a>(
        &'a mut self,
        scene: &'a mut SceneBuffer,
        backdrops: &'a mut Backdrops,
    ) -> FrameRecorder<'a> {
        FrameRecorder::new(self, scene, backdrops, None)
    }

    /// Submits the pending uploads and layer draws when no frame follows (when idle). `None`
    /// if nothing was pending. On an error they stay pending, as in
    /// [`FrameRecorder::finish`].
    pub fn flush_uploads(&mut self) -> Result<Option<RenderFence>, RenderError> {
        if self.uploads.is_empty() && self.offscreen.is_empty() {
            return Ok(None);
        }
        let gpu = self.gpu.clone();
        let mut s = gpu.begin_submission()?;
        let paths = self.record_prologue(&mut s, None)?;
        let submitted = s.submit();
        self.settle_uploads(&submitted);
        self.note_color_paths(&submitted, paths);
        Ok(Some(submitted?))
    }

    /// Records the start of every submission (ADR-003's M4 addendum, 2 and 4): the pending
    /// snapshots, then the pending uploads, then the pending layer draws and thumbnail draws,
    /// then the fill of the thumbnails' mip chains, each kind timed apart
    /// ([`Pass::Snapshot`], [`Pass::Upload`], [`Pass::Layer`], [`Pass::MipGen`]; a kind
    /// without a draw has no time). They all stay pending until the submission settles
    /// ([`settle_uploads`](Self::settle_uploads)); a snapshot or a layer draw that cannot be
    /// recorded is dropped with its error, with the draws that sample its image, directly or
    /// through other draws. A frame's submission (`users`) also records the queued UI fills
    /// its budget decided, before the layers, and draws its layers' user draws with its
    /// lookup, timed apart ([`Pass::User`]); any other submission records no fill (their
    /// verdicts are undecided again: J-7431) and draws the layers' user draws' fallbacks.
    /// Returns the color paths the recorded draws took.
    pub(crate) fn record_prologue(
        &mut self,
        s: &mut Submission<'_>,
        users: Option<FrameUsers<'_>>,
    ) -> Result<ColorPaths, GpuError> {
        let mut paths = ColorPaths::NONE;
        let mut took = |ops: &[DrawOp<Texture>]| paths = paths | drawn_color_paths(ops);
        let pipelines = &self.pipelines;
        let snapshots = self.offscreen.record(Phase::Snapshot, |target, ops| {
            took(ops);
            record_offscreen(s, target, ops, Phase::Snapshot, None, |kind| {
                pipelines.get(kind, None)
            })
        })?;
        if snapshots {
            s.mark_time(Pass::Snapshot.tag());
        }
        self.uploads.record_into(s)?;
        s.mark_time(Pass::Upload.tag());
        // G6: a frame's queued UI fills, before the layers that may sample them.
        if let Some(inputs) = &users {
            let exact = self
                .fills
                .recorded()
                .any(|fill| matches!(fill.verdict, crate::user_fill::FillVerdict::Draw));
            if exact {
                s.begin_exact_section();
            }
            let mut recorded = false;
            for fill in self.fills.recorded() {
                let blank = inputs.blank.map(|blank| blank.input(None));
                recorded |= crate::frame::record_fill(
                    s,
                    &fill.target,
                    &fill.draw,
                    fill.verdict,
                    blank,
                    inputs.users,
                )?;
            }
            match (recorded, exact) {
                (true, true) => s.end_exact_section(Pass::User.tag()),
                (true, false) => s.mark_time(Pass::User.tag()),
                (false, _) => {}
            }
        } else {
            self.fills.undecide();
        }
        let pipelines = &self.pipelines;
        let layers = self.offscreen.record(Phase::Layer, |target, ops| {
            took(ops);
            record_offscreen(s, target, ops, Phase::Layer, users.as_ref(), |kind| {
                pipelines.get(kind, None)
            })
        })?;
        let mut thumbnails = Vec::new();
        let pipelines = &self.pipelines;
        let drew = self.offscreen.record(Phase::Thumbnail, |target, ops| {
            took(ops);
            record_offscreen(s, target, ops, Phase::Thumbnail, None, |kind| {
                pipelines.get(kind, None)
            })?;
            thumbnails.push(target.clone());
            Ok::<_, GpuError>(())
        })?;
        if layers || drew {
            s.mark_time(Pass::Layer.tag());
        }
        for thumbnail in &thumbnails {
            let image = thumbnail
                .offscreen_image()
                .expect("only offscreen images are queued");
            s.generate_mips(image)?;
        }
        if !thumbnails.is_empty() {
            s.mark_time(Pass::MipGen.tag());
        }
        Ok(paths)
    }

    /// Turns the user draws of the pending layer draws that `budget` refuses, or whose
    /// pipeline `ready` does not hold, into their fallbacks, in the order a submission records
    /// them (a frame's common budget, after its queued fills; J-7313). Each counts its area
    /// within its layer. The pipelines of the draws left that shade a pixel, as the scene's
    /// (J-7397).
    pub(crate) fn resolve_layer_user_draws(
        &mut self,
        budget: &mut crate::UserBudget,
        ready: &impl Fn(&crate::UserDrawKey) -> Option<crate::UserShaderCost>,
    ) -> Vec<crate::UserDrawKey> {
        let mut drawn = Vec::new();
        self.offscreen.visit_ops_mut(Phase::Layer, |layer, ops| {
            let size = layer.size();
            let layer = Rect::from_size(
                Size::<i32, Framebuffer>::new(size.w(), size.h())
                    .expect("a texture's size is valid"),
            );
            drawn.extend(crate::plan::resolve_user_draws(ops, layer, budget, ready));
        });
        drawn
    }

    /// Whether a pending layer draw holds a user draw.
    pub(crate) fn layers_have_user_draws(&self) -> bool {
        self.offscreen.has_user_draws(Phase::Layer)
    }

    /// Settles the pending uploads, snapshots and layer draws after the submission they were
    /// recorded into.
    pub(crate) fn settle_uploads(&mut self, submitted: &Result<RenderFence, SubmitError>) {
        self.uploads.settle(submitted);
        self.offscreen.settle(submitted);
        self.fills.settle(submitted.is_ok());
    }

    /// The pipeline of `kind`. The encode pipeline writes targets of `encode` (`None` for
    /// the scene's pipelines, which write the scene's own format).
    pub(crate) fn pipeline(&self, kind: PipelineKind, encode: Option<EncodeFormat>) -> &Pipeline {
        self.pipelines.get(kind, encode)
    }
}

impl Pipelines {
    /// The pipeline of `kind` (see [`Renderer::pipeline`]).
    fn get(&self, kind: PipelineKind, encode: Option<EncodeFormat>) -> &Pipeline {
        let p = self;
        match kind {
            PipelineKind::Clear => &p.clear,
            PipelineKind::Solid => &p.solid,
            PipelineKind::TextureReplace => &p.texture_replace,
            PipelineKind::TextureOver => &p.texture_over,
            PipelineKind::Invert => &p.invert,
            PipelineKind::Delay => &p.delay,
            PipelineKind::Plane => &p.plane,
            PipelineKind::Crossfade => &p.crossfade,
            PipelineKind::Sdf => match encode {
                None => &p.sdf,
                Some(format) => {
                    let i = EncodeFormat::ALL.iter().position(|&f| f == format);
                    &p.scanout_sdf[i.expect("every encode format")]
                }
            },
            PipelineKind::ScanoutTexture => {
                let format = encode.expect("a scanout texture draws on a target");
                let i = EncodeFormat::ALL.iter().position(|&f| f == format);
                &p.scanout_texture[i.expect("every encode format")]
            }
            PipelineKind::ScanoutTextureCorrected => p
                .corrected
                .scanout_texture(encode.expect("a scanout texture draws on a target")),
            PipelineKind::EncodeCorrected => p
                .corrected
                .encode(encode.expect("an encode writes a target")),
            PipelineKind::Mesh => &p.mesh,
            PipelineKind::TextureColorReplace => &p.texture_color_replace,
            PipelineKind::TextureColorOver => &p.texture_color_over,
            PipelineKind::PlaneColor => &p.plane_color,
            PipelineKind::CrossfadeAdapt => &p.crossfade_adapt,
            PipelineKind::MeshAdapt => &p.mesh_adapt,
            PipelineKind::BlurDown => &p.blur_down,
            PipelineKind::GlassOver => &p.glass_over,
            PipelineKind::GlassReplace => &p.glass_replace,
            PipelineKind::MeshGlass => &p.mesh_glass,
            PipelineKind::GradientFill => &p.gradient_fill,
            PipelineKind::ImageFill => &p.image_fill,
            PipelineKind::Sky => &p.sky,
            PipelineKind::Blended { base, pass } => {
                let b = BlendBase::ALL.iter().position(|&x| x == base);
                let i = BlendPass::ALL.iter().position(|&x| x == pass);
                &p.blended[b.expect("every base")][i.expect("every pass")]
            }
            #[cfg(any(test, feature = "s7-hang", feature = "gpu-tests"))]
            PipelineKind::BoundedLoop => {
                unreachable!("the bounded loop has a pipeline of its own (hang::BoundedLoop)")
            }
            PipelineKind::User(_) => {
                unreachable!("a user pipeline is the frame's lookup's (crate::user_lookup)")
            }
            PipelineKind::Encode => match encode.expect("an encode writes a target") {
                EncodeFormat::Bgra8 => &p.encode_bgra,
                EncodeFormat::Rgba8 => &p.encode_rgba,
                EncodeFormat::A2r10g10b10 => &p.encode_a2r10g10b10,
                EncodeFormat::A2b10g10r10 => &p.encode_a2b10g10r10,
            },
        }
    }
}

/// Creates the pipeline of `kind` on `gpu`, which writes images of `target`.
fn create_pipeline(
    gpu: &GpuDevice,
    kind: PipelineKind,
    target: ImageFormat,
) -> Result<Pipeline, GpuError> {
    let (vertex, fragment) = kind.shaders();
    gpu.create_pipeline(&PipelineDesc {
        vertex,
        fragment,
        target,
        blend: kind.blend(),
        geometry: kind.geometry(),
    })
}

/// What a frame's submission draws users' shaders with outside its scene (its queued UI
/// fills, G6; its layers' user draws, J-7313): the frame's user pipelines and the scene's
/// transparent image.
pub(crate) struct FrameUsers<'f> {
    pub(crate) users: Option<&'f dyn crate::user_lookup::UserPipelineLookup>,
    pub(crate) blank: Option<&'f Texture>,
    /// Whether the user draws are timed apart ([`Pass::User`]), else with the pass the
    /// recorder marks after them.
    pub(crate) timed_apart: bool,
}

/// The color paths the operations `ops` take where they draw (an operation without damage
/// draws nothing).
pub(crate) fn drawn_color_paths(ops: &[DrawOp<Texture>]) -> ColorPaths {
    ops.iter()
        .filter(|op| !op.damage().is_empty())
        .fold(ColorPaths::NONE, |paths, op| paths | op.color_paths())
}

/// The size of a dmabuf to import. A size beyond `i32` is larger than any device supports.
fn import_size<S>(d: &DmabufDesc<'_>) -> Result<Size<i32, S>, ImportError> {
    let w = i32::try_from(d.width).map_err(|_| ImportError::TooLarge)?;
    let h = i32::try_from(d.height).map_err(|_| ImportError::TooLarge)?;
    Size::new(w, h).map_err(|_| ImportError::TooLarge)
}

/// The image of a sampled texture of `size` that uploads write; its alpha is ignored if
/// `opaque`.
fn upload_desc(
    format: ImageFormat,
    opaque: bool,
    size: Size<i32, Buffer>,
    category: MemoryCategory,
) -> ImageDesc {
    ImageDesc {
        width: size.w().unsigned_abs(),
        height: size.h().unsigned_abs(),
        format,
        usage: ImageUsage {
            sampled: true,
            render_target: false,
            upload_dst: true,
            copy_src: false,
        },
        opaque,
        category,
        mip_levels: 1,
    }
}

/// The image that uploads into `t` write, with the mark that `t` holds its contents once
/// one is submitted; an error for an imported dmabuf texture.
fn upload_dst(t: &Texture) -> Result<(&Image, FillMark), RenderError> {
    let image = t
        .upload_image()
        .ok_or(GpuError::Contract(ContractError::MissingUsage {
            needed: "upload_dst (a texture made from pixels)",
        }))?;
    Ok((image, t.fill_mark()))
}

/// A rendering operation failed.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// A GPU operation failed.
    #[error(transparent)]
    Gpu(#[from] GpuError),
    /// A dmabuf could not be imported.
    #[error(transparent)]
    Import(#[from] ImportError),
    /// The submission failed.
    #[error(transparent)]
    Submit(#[from] SubmitError),
    /// The target or scene has no pixels.
    #[error("the render target is empty")]
    EmptyTarget,
    /// A new offscreen image would take the pool past its budget, even with every idle
    /// image let go ([`Renderer::lease_offscreen`]).
    #[error(
        "an offscreen image of {needed} bytes is past the pool's budget of {budget} ({in_use} in use)"
    )]
    OverBudget {
        /// The new image's bytes.
        needed: u64,
        /// The budget.
        budget: u64,
        /// The bytes of the images leased and returning.
        in_use: u64,
    },
    /// A snapshot would sample an offscreen image ([`Renderer::draw_snapshot`]).
    #[error("a snapshot samples an offscreen image")]
    SnapshotOfOffscreen,
    /// The memory for the images of a frame's blurs (its output's chain of halved scenes and
    /// its blurs' own images) ran out, or they would hold more than the output's
    /// [`BLUR_BYTES`](crate::BLUR_BYTES) (as out of the effect cache's memory): the frame
    /// drew nothing. Its glasses can draw their tint alone instead (m6-plan 4.3a: the
    /// output's blur falls back). A device loss there is [`RenderError::Gpu`].
    #[error("the blur's images could not be allocated: {0}")]
    BlurImages(#[source] GpuError),
    /// The frame's delay would exceed [`FrameRecorder::MAX_DELAY_ITERATIONS`].
    #[error("the frame's delay would exceed {max} iterations")]
    DelayTooLong {
        /// The largest delay of a frame.
        max: u32,
    },
    /// The offscreen image to encode holds nothing drawn: no draw of it was recorded since its
    /// lease and none is pending (its draw was dropped), so its pixels are undefined
    /// ([`Renderer::encode_offscreen`]).
    #[error("the offscreen image holds nothing drawn")]
    UndrawnOffscreen,
}

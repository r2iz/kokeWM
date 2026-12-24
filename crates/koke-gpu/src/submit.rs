// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording and submitting work: one command buffer and one `vkQueueSubmit2` per submission.
//!
//! Resource state (image layouts and last uses) changes only when a submission succeeds:
//! recording collects the changes in a [`PendingState`], which `submit` writes after the
//! queue accepted the work and drops otherwise. A submission keeps every resource it
//! records alive until it is submitted or dropped.
//!
//! A submission acquires each foreign image (an import of a dma-buf buffer object, BO) from
//! the foreign queue family on its first use and releases it when submitted. Several
//! imports of one BO may be read in one submission, each acquired and released on its own;
//! a BO that the submission writes is used through that one import. The first use of an
//! import waits on the device's own timeline for the BO's last use, through any import, if
//! that is still pending ([`OwnWait`]). Other users of a BO are waited for through its
//! implicit fences: their writes before it is read, their reads and writes before it is
//! written. Render passes leave the writers of an import to the caller if it waits for them
//! itself ([`GpuDevice::import_awaited_dmabuf`]).

use std::marker::PhantomData;
use std::os::fd::BorrowedFd;
use std::rc::Rc;

use ash::vk;
use koke_resource::retire::GpuPoint;

use crate::barrier::{self, BarrierDesc, Contents, ForeignAcquire, ImageUse, Levels};
use crate::device::{DescriptorArena, DeviceShared, Garbage, GpuDevice, Mark, Marks, Slot};
use crate::dmabuf::sync::{Access, export_sync_file, import_sync_file};
use crate::dmabuf::{ForeignImage, ForeignUsage};
use crate::error::{ContractError, GpuError, SubmitError};
use crate::image::Image;
use crate::memory::{HostAccess, HostBuffer, Placement};
use crate::mip;
use crate::pipeline::{Pipeline, SharedLayout};
use crate::spirv_iface::{MAX_PUSH_BYTES, SAMPLER_BINDINGS};
use crate::submit_plan::{self, OwnWait, PendingState, RecordOrder, Step};
use crate::sync::{self, RenderFence, SyncFile};
use crate::upload_layout::{StagingRows, UploadLayout};

/// A rectangle in pixels of an image.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PxRect {
    /// The left edge.
    pub x: i32,
    /// The top edge.
    pub y: i32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

impl PxRect {
    /// True if the rectangle is not empty and lies inside an image of `size`.
    fn inside(&self, size: (u32, u32)) -> bool {
        let right = i64::from(self.x) + i64::from(self.width);
        let bottom = i64::from(self.y) + i64::from(self.height);
        self.width > 0
            && self.height > 0
            && self.x >= 0
            && self.y >= 0
            && right <= i64::from(size.0)
            && bottom <= i64::from(size.1)
    }

    /// The intersection with `other`, or `None` if it is empty.
    fn intersect(&self, other: &PxRect) -> Option<PxRect> {
        let x0 = i64::from(self.x).max(i64::from(other.x));
        let y0 = i64::from(self.y).max(i64::from(other.y));
        let x1 = (i64::from(self.x) + i64::from(self.width))
            .min(i64::from(other.x) + i64::from(other.width));
        let y1 = (i64::from(self.y) + i64::from(self.height))
            .min(i64::from(other.y) + i64::from(other.height));
        (x1 > x0 && y1 > y0).then(|| PxRect {
            x: i32::try_from(x0).unwrap_or(i32::MAX),
            y: i32::try_from(y0).unwrap_or(i32::MAX),
            width: u32::try_from(x1 - x0).unwrap_or(0),
            height: u32::try_from(y1 - y0).unwrap_or(0),
        })
    }

    /// The rectangle of a submission that is known to be inside its image.
    fn vk(&self) -> vk::Rect2D {
        vk::Rect2D {
            offset: vk::Offset2D {
                x: self.x,
                y: self.y,
            },
            extent: vk::Extent2D {
                width: self.width,
                height: self.height,
            },
        }
    }
}

/// The target of a render pass.
#[derive(Copy, Clone, Debug)]
pub enum Target<'a> {
    /// A device-owned image.
    Image(&'a Image),
    /// An imported dmabuf.
    Foreign(&'a ForeignImage),
}

/// An image read by a render pass or a copy.
#[derive(Copy, Clone, Debug)]
pub enum Input<'a> {
    /// A device-owned image.
    Image(&'a Image),
    /// An imported dmabuf of one color plane (RGB).
    Foreign(&'a ForeignImage),
    /// One color plane of an imported YCbCr dmabuf (0: Y, 1: CbCr), sampled through its
    /// plane view (ADR-029 decision 29's shader path): a render pass input only. Both planes
    /// of one import may be inputs of one pass.
    Plane(&'a ForeignImage, u32),
}

impl<'a> Target<'a> {
    fn belongs_to(&self, device: &DeviceShared) -> bool {
        match self {
            Target::Image(i) => i.belongs_to(device),
            Target::Foreign(f) => f.belongs_to(device),
        }
    }

    fn foreign(&self) -> Option<&'a ForeignImage> {
        match *self {
            Target::Foreign(f) => Some(f),
            Target::Image(_) => None,
        }
    }

    fn device_epoch(&self) -> crate::DeviceEpoch {
        match self {
            Target::Image(i) => i.device_epoch(),
            Target::Foreign(f) => f.device_epoch(),
        }
    }
}

impl<'a> Input<'a> {
    fn belongs_to(&self, device: &DeviceShared) -> bool {
        match self {
            Input::Image(i) => i.belongs_to(device),
            Input::Foreign(f) | Input::Plane(f, _) => f.belongs_to(device),
        }
    }

    fn foreign(&self) -> Option<&'a ForeignImage> {
        match *self {
            Input::Foreign(f) => Some(f),
            Input::Plane(f, plane) => Some(f.backing(plane)),
            Input::Image(_) => None,
        }
    }

    fn device_epoch(&self) -> crate::DeviceEpoch {
        match self {
            Input::Image(i) => i.device_epoch(),
            Input::Foreign(f) | Input::Plane(f, _) => f.device_epoch(),
        }
    }
}

/// The error of a resource of another device, of `object`'s generation, given to a
/// submission of the device of `device`'s generation: [`GpuError::StaleDevice`] when the
/// generations differ (an object left from before a device-loss rebuild, ADR-021), and
/// [`ContractError::WrongDevice`] when they match (two devices opened independently).
fn cross_device(object: crate::DeviceEpoch, device: crate::DeviceEpoch) -> GpuError {
    if object == device {
        ContractError::WrongDevice.into()
    } else {
        GpuError::StaleDevice
    }
}

/// What a render pass does with the previous contents of the target.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Load {
    /// Clears the area to a color.
    Clear([f32; 4]),
    /// Keeps the contents.
    Preserve,
    /// Discards the contents.
    Discard,
}

/// Texture filtering.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Filter {
    /// Nearest texel of level 0.
    Nearest,
    /// Bilinear, of level 0.
    Linear,
    /// Trilinear over every level, anisotropic up to 16 (or the device's limit): for an image
    /// with a mip chain ([`Submission::generate_mips`]) drawn smaller than it is.
    LinearMipmap,
}

/// The textures of one draw by sampler binding of the shared layout (0 and 1): each an index
/// into the pass inputs and its filter, `None` for a binding the pipeline does not sample.
pub type Textures = [Option<(usize, Filter)>; SAMPLER_BINDINGS];

/// One submission being recorded. Dropping it without [`Submission::submit`] submits
/// nothing and leaves every resource's state unchanged.
#[derive(Debug)]
pub struct Submission<'d> {
    /// Logical copy payloads, excluding staging padding and shader traffic.
    upload_bytes: u64,
    readback_bytes: u64,
    device: &'d GpuDevice,
    /// `None` once submitted.
    slot: Option<Slot>,
    pending: PendingState,
    /// Temporary wait semaphores, waited at ALL_COMMANDS.
    waits: Vec<vk::Semaphore>,
    /// A fence that could not be waited for on the GPU; [`Submission::submit`] fails with it.
    wait_error: Option<GpuError>,
    /// The point of the device's own timeline to wait for.
    own_wait: OwnWait,
    keep: Keep,
    foreign: Vec<ForeignUse>,
    /// The foreign images whose implicit fences this submission already waits for, and for
    /// which access. The fences belong to the BO, so one entry covers every import of it.
    implicit_waits: Vec<(ForeignImage, Access)>,
    /// Where the recording is in the order of passes and uploads (ADR-014 addendum M4, 4).
    order: RecordOrder,
    /// A render pass has begun and its [`RenderPass`] has not been dropped. Leaking the pass
    /// is safe, so the next command outside a pass ends it first ([`Submission::end_pass`]).
    pass_open: bool,
    /// The timestamps of the sections marked so far, if the submission writes them.
    marks: Option<Marks>,
}

/// The resources a submission records, kept alive until it is submitted or dropped.
#[derive(Debug, Default)]
struct Keep {
    images: Vec<Image>,
    pipelines: Vec<Pipeline>,
    buffers: Vec<HostBuffer>,
}

impl Keep {
    fn image(&mut self, image: &Image) {
        if !self.images.iter().any(|i| i.same(image)) {
            self.images.push(image.clone());
        }
    }

    fn pipeline(&mut self, pipeline: &Pipeline) {
        if !self
            .pipelines
            .iter()
            .any(|p| p.handle() == pipeline.handle())
        {
            self.pipelines.push(pipeline.clone());
        }
    }
}

/// Lists that every recording fills anew, kept with its slot so that recording allocates none
/// of them once they have grown.
#[derive(Debug, Default)]
pub(crate) struct Scratch {
    /// The image barriers queued for the next [`Submission::record_barriers`].
    barriers: Vec<vk::ImageMemoryBarrier2<'static>>,
    /// The sampled views of a render pass's inputs.
    views: Vec<vk::ImageView>,
    /// The semaphore waits of the submission.
    waits: Vec<vk::SemaphoreSubmitInfo<'static>>,
}

impl Scratch {
    /// Queues the barrier `b` of `levels` of `image`.
    fn queue_barrier(&mut self, image: vk::Image, levels: Levels, b: &BarrierDesc) {
        self.barriers.push(
            vk::ImageMemoryBarrier2::default()
                .image(image)
                .src_stage_mask(b.src_stage)
                .src_access_mask(b.src_access)
                .dst_stage_mask(b.dst_stage)
                .dst_access_mask(b.dst_access)
                .old_layout(b.old_layout)
                .new_layout(b.new_layout)
                .src_queue_family_index(b.src_queue_family)
                .dst_queue_family_index(b.dst_queue_family)
                .subresource_range(levels.vk()),
        );
    }
}

/// A foreign image that the submission acquired from the foreign queue family.
#[derive(Debug)]
struct ForeignUse {
    image: ForeignImage,
    /// Rendered to: gets the write fence after the submit.
    written: bool,
}

/// Starts a recording on `slot`.
pub(crate) fn begin(device: &GpuDevice, mut slot: Slot) -> Result<Submission<'_>, GpuError> {
    let shared = &device.0;
    slot.scratch.barriers.clear();
    // SAFETY: the slot's command buffer is not in use: it is new, or its submission has
    // completed, or it was reset when its recording was dropped.
    let begun = unsafe {
        shared.device.begin_command_buffer(
            slot.command_buffer,
            &vk::CommandBufferBeginInfo::default()
                .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
        )
    };
    if let Err(e) = begun {
        shared.give_back_slot(slot);
        return Err(shared.error("vkBeginCommandBuffer", e));
    }
    shared.set_recording(true);
    let marks = match (shared.timestamps(), slot.queries) {
        (Some(timestamps), Some(first)) => {
            timestamps.begin(&shared.device, slot.command_buffer, first)
        }
        _ => None,
    };
    Ok(Submission {
        upload_bytes: 0,
        readback_bytes: 0,
        device,
        slot: Some(slot),
        pending: PendingState::default(),
        waits: Vec::new(),
        wait_error: None,
        own_wait: OwnWait::default(),
        keep: Keep::default(),
        foreign: Vec::new(),
        implicit_waits: Vec::new(),
        order: RecordOrder::default(),
        pass_open: false,
        marks,
    })
}

impl<'d> Submission<'d> {
    /// Bytes recorded for uploads and readbacks, excluding row padding.
    #[cfg(feature = "testing")]
    pub fn transfer_bytes(&self) -> (u64, u64) {
        (self.upload_bytes, self.readback_bytes)
    }

    fn shared(&self) -> &'d DeviceShared {
        &self.device.0
    }

    fn cb(&self) -> vk::CommandBuffer {
        self.slot
            .as_ref()
            .expect("a recording submission has its slot")
            .command_buffer
    }

    fn scratch(&mut self) -> &mut Scratch {
        &mut self
            .slot
            .as_mut()
            .expect("a recording submission has its slot")
            .scratch
    }

    /// Ends a render pass whose [`RenderPass`] was leaked instead of dropped.
    fn end_pass(&mut self) {
        if self.pass_open {
            // SAFETY: the command buffer is recording inside the pass that `render` began.
            unsafe { self.shared().device.cmd_end_rendering(self.cb()) };
            self.pass_open = false;
        }
    }

    /// Ends a section of the submission named `tag`: the GPU writes a timestamp once all the
    /// work recorded so far is done, so the section is the work since the previous mark (or
    /// the submission's start). Read the sections with [`GpuDevice::submission_times`]
    /// once the submission has completed. Does nothing on a queue that writes no timestamps.
    /// A submission holds 63 marks: while only the ones [`Submission::reserve_marks`] kept are
    /// left, the mark is skipped and its work joins the next section (the latest skipped tag
    /// names it if no other mark ends it); a submission whose marks do not fit has unknown
    /// times.
    pub fn mark_time(&mut self, tag: u16) {
        self.mark(Mark::Plain(tag));
    }

    /// Keeps `n` of the submission's marks for its exact sections and its end, on top of what
    /// it kept already: each exact section takes up to two, and one more ends the work after
    /// the last mark if [`Submission::mark_time`] skipped some.
    pub fn reserve_marks(&mut self, n: u32) {
        if let Some(marks) = &mut self.marks {
            marks.reserve(n);
        }
    }

    /// Starts a section that is timed alone, from the reserved marks: if a mark was skipped
    /// since the last one written, its work is ended here, under the latest skipped tag.
    pub fn begin_exact_section(&mut self) {
        self.mark(Mark::Settle);
    }

    /// Ends the section [`Submission::begin_exact_section`] started, named `tag`, from the
    /// reserved marks.
    pub fn end_exact_section(&mut self, tag: u16) {
        self.mark(Mark::Exact(tag));
    }

    fn mark(&mut self, mark: Mark) {
        self.end_pass();
        let shared = self.shared();
        let cb = self.cb();
        if let (Some(marks), Some(timestamps)) = (&mut self.marks, shared.timestamps()) {
            timestamps.mark(&shared.device, cb, marks, mark);
        }
    }

    /// Waits for `f` before the submission runs (a temporary SYNC_FD semaphore import,
    /// waited at ALL_COMMANDS and retired at this submission's point). Never blocks: if the
    /// fence cannot be imported, [`Submission::submit`] fails with that error instead.
    pub fn wait_for(&mut self, f: SyncFile) {
        if f.is_signaled() {
            return;
        }
        match sync::import_wait_semaphore(self.shared(), f) {
            Ok(semaphore) => self.waits.push(semaphore),
            Err((e, _)) => {
                // Warn, not error: the fence may come from a client.
                tracing::warn!("cannot wait for a sync_file on the GPU: {e}");
                self.wait_error.get_or_insert(e);
            }
        }
    }

    /// Copies `rects` of `src` (rows of `stride` bytes) into level 0 of `dst` through staging
    /// memory: [`GpuDevice::stage_upload`] followed by [`Submission::record_upload`]. An
    /// error after a render pass that is not marked before uploads
    /// ([`ContractError::UploadAfterPass`]), for an image of another device, without
    /// `upload_dst` usage, out of bounds, or for rectangles that overlap
    /// ([`ContractError::OverlappingRegions`]).
    pub fn upload(
        &mut self,
        dst: &Image,
        rects: &[PxRect],
        src: &[u8],
        stride: u32,
    ) -> Result<(), GpuError> {
        if !dst.belongs_to(self.shared()) {
            return Err(cross_device(dst.device_epoch(), self.shared().epoch));
        }
        self.order.admits(Step::Upload)?;
        match stage_upload(&self.device.0, dst, rects, src, stride)? {
            Some(staged) => self.record_upload(staged),
            None => Ok(()),
        }
    }

    /// Records the copy of pixels staged by [`GpuDevice::stage_upload`]. It may follow the
    /// passes marked before uploads ([`Submission::render_before_uploads`]): the tracked uses
    /// order it after their reads. An error after a render pass that is not marked
    /// ([`ContractError::UploadAfterPass`]) or for an upload staged on another device; the
    /// staged memory is then freed.
    pub fn record_upload(&mut self, staged: StagedUpload) -> Result<(), GpuError> {
        if !staged.dst.belongs_to(self.shared()) {
            return Err(cross_device(staged.dst.device_epoch(), self.shared().epoch));
        }
        self.order.admits(Step::Upload)?;
        let StagedUpload {
            dst,
            buffer,
            regions,
        } = staged;
        self.end_pass();
        self.use_image(&dst, ImageUse::CopyDst, Contents::Preserve);
        self.record_barriers(&[]);
        // SAFETY: the command buffer is recording outside a render pass (ended above); the
        // staging buffer holds every region, inside the image (checked when staged), and
        // the image is in TRANSFER_DST_OPTIMAL (barrier above).
        unsafe {
            self.shared().device.cmd_copy_buffer_to_image(
                self.cb(),
                buffer.placement().buffer,
                dst.handle(),
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &regions,
            );
        }
        for region in &regions {
            let size = region.image_extent;
            self.upload_bytes += u64::from(size.width)
                * u64::from(size.height)
                * u64::from(dst.format().pixel_bytes());
        }
        self.pending.touch(buffer.state());
        self.keep.buffers.push(buffer);
        self.order = self.order.after(Step::Upload);
        Ok(())
    }

    /// Records the copy of `planes` into the color planes of `dst`, an import that fills a
    /// YCbCr dmabuf (`dmabuf::import_for_fill`): each plane's rows from the top, tightly
    /// packed in the bytes its plane view reads (one copy region per plane, into its aspect).
    /// It comes before the submission's render passes, as an upload does, and the BO gets the
    /// submission's write fence. An error for an import of another device or that was not
    /// created to be filled (`MissingUsage`), and for contents that are not one slice of
    /// exactly each plane's bytes (`OutOfBounds`).
    pub(crate) fn fill_planes(
        &mut self,
        dst: &ForeignImage,
        planes: &[&[u8]],
    ) -> Result<(), GpuError> {
        if !dst.belongs_to(self.shared()) {
            return Err(cross_device(dst.device_epoch(), self.shared().epoch));
        }
        self.order.admits(Step::Upload)?;
        if !dst.fillable() {
            return Err(missing("upload_dst"));
        }
        let color = crate::format::color_planes(dst.format());
        let extents: Vec<(u32, u32, usize)> = color
            .iter()
            .map(|p| {
                let (pw, ph) = p.extent(dst.size());
                let len = u64::from(pw) * u64::from(ph) * u64::from(p.texel_bytes);
                (pw, ph, usize::try_from(len).unwrap_or(usize::MAX))
            })
            .collect();
        let fits = planes.len() == extents.len()
            && planes.iter().zip(&extents).all(|(p, e)| p.len() == e.2);
        if !fits {
            return Err(ContractError::OutOfBounds {
                what: "the contents of the color planes",
            }
            .into());
        }
        self.check_aliases([(dst, true)].into_iter())?;
        let total = extents.iter().map(|e| e.2).sum();
        let mut buffer = HostBuffer::new(&self.device.0, total, HostAccess::OneShot)?;
        let Placement {
            buffer: staging,
            offset: base,
            ..
        } = buffer.placement();
        let mut regions = Vec::with_capacity(planes.len());
        {
            let bytes = buffer.write();
            let mut offset = 0usize;
            for (i, (plane, &(pw, ph, len))) in planes.iter().zip(&extents).enumerate() {
                bytes[offset..offset + len].copy_from_slice(plane);
                let aspect = [vk::ImageAspectFlags::PLANE_0, vk::ImageAspectFlags::PLANE_1]
                    .get(i)
                    .copied()
                    .unwrap_or(vk::ImageAspectFlags::PLANE_2);
                regions.push(
                    vk::BufferImageCopy::default()
                        .buffer_offset(base + offset as u64)
                        .image_subresource(
                            vk::ImageSubresourceLayers::default()
                                .aspect_mask(aspect)
                                .mip_level(0)
                                .base_array_layer(0)
                                .layer_count(1),
                        )
                        .image_extent(vk::Extent3D {
                            width: pw,
                            height: ph,
                            depth: 1,
                        }),
                );
                offset += len;
            }
        }
        buffer.flush()?;
        self.wait_for_implicit_fences(dst, Access::Write)?;
        self.end_pass();
        self.use_foreign(dst, ImageUse::CopyDst, Contents::Discard, true);
        self.record_barriers(&[]);
        // SAFETY: the command buffer is recording outside a render pass (ended above); the
        // staging buffer holds every region, each a whole color plane of the image (checked
        // above), which is in TRANSFER_DST_OPTIMAL (barrier above) and was created with
        // TRANSFER_DST (`fillable`).
        unsafe {
            self.shared().device.cmd_copy_buffer_to_image(
                self.cb(),
                staging,
                dst.handle(),
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &regions,
            );
        }
        self.upload_bytes += total as u64;
        self.pending.touch(buffer.state());
        self.keep.buffers.push(buffer);
        self.order = self.order.after(Step::Upload);
        Ok(())
    }

    /// Records the copy of tightly packed RGB `pixels` into `dst`, an import created to fill
    /// a sample-only RGB dmabuf (`dmabuf::import_rgb_for_fill`). Follows the same ordering and
    /// barrier discipline as [`Submission::fill_planes`].
    pub(crate) fn fill_image(&mut self, dst: &ForeignImage, pixels: &[u8]) -> Result<(), GpuError> {
        if !dst.belongs_to(self.shared()) {
            return Err(cross_device(dst.device_epoch(), self.shared().epoch));
        }
        self.order.admits(Step::Upload)?;
        if !dst.fillable() {
            return Err(missing("upload_dst"));
        }
        let Some(bpp) = crate::format::pixel_bytes(dst.format()) else {
            return Err(ContractError::FormatMismatch.into());
        };
        let (w, h) = dst.size();
        let needed = u64::from(w) * u64::from(h) * u64::from(bpp);
        if pixels.len() as u64 != needed {
            return Err(ContractError::OutOfBounds {
                what: "the contents of the RGB image",
            }
            .into());
        }
        self.check_aliases([(dst, true)].into_iter())?;
        let mut buffer = HostBuffer::new(&self.device.0, pixels.len(), HostAccess::OneShot)?;
        buffer.write()[..pixels.len()].copy_from_slice(pixels);
        buffer.flush()?;
        self.wait_for_implicit_fences(dst, Access::Write)?;
        self.end_pass();
        self.use_foreign(dst, ImageUse::CopyDst, Contents::Discard, true);
        self.record_barriers(&[]);
        let region = vk::BufferImageCopy::default()
            .buffer_offset(buffer.placement().offset)
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .mip_level(0)
                    .base_array_layer(0)
                    .layer_count(1),
            )
            .image_extent(vk::Extent3D {
                width: w,
                height: h,
                depth: 1,
            });
        // SAFETY: the command buffer is outside a render pass; the staging buffer holds the
        // whole image (`needed` bytes); `dst` is in TRANSFER_DST_OPTIMAL and has TRANSFER_DST.
        unsafe {
            self.shared().device.cmd_copy_buffer_to_image(
                self.cb(),
                buffer.placement().buffer,
                dst.handle(),
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
        }
        self.upload_bytes += needed;
        self.pending.touch(buffer.state());
        self.keep.buffers.push(buffer);
        self.order = self.order.after(Step::Upload);
        Ok(())
    }

    /// Starts a render pass marked before uploads: like [`Submission::render`], for a pass
    /// that must read textures before the submission's uploads overwrite them (a snapshot of
    /// a window's surfaces; ADR-014 addendum M4, 4). The passes marked so come first in a
    /// submission: [`ContractError::PassOrder`] after an upload or an unmarked pass. Uploads
    /// may follow them; the tracked uses order each upload's write after their reads.
    pub fn render_before_uploads<'s>(
        &'s mut self,
        target: Target<'s>,
        load: Load,
        area: PxRect,
        inputs: &[Input<'s>],
    ) -> Result<RenderPass<'s>, GpuError> {
        self.begin_pass(target, load, area, inputs, Step::PassBeforeUploads)
    }

    /// Starts a render pass on `area` of `target`. The viewport is always the whole
    /// target: the area only limits rendering and the initial scissor, so draws place
    /// their quads in coordinates of the whole target whatever the area. An error if the
    /// target is one of the inputs (or an import of the same buffer object), if the pass
    /// writes a buffer object that the submission uses through another import or reads one
    /// that it writes through another import ([`ContractError::AliasedImport`]), if the target
    /// exceeds [`GpuDevice::max_render_size`], if the area is empty, negative or outside the
    /// target, if the target or an input belongs to another device, or on missing usage.
    /// A foreign input's pending writers, unless the caller waits for them
    /// ([`ForeignImage::writers_awaited`]), and a foreign target's pending readers and
    /// writers, unless the caller waits for them ([`ForeignImage::users_awaited`]) (their
    /// implicit fences), are waited for first; an error if they cannot be exported. Uploads
    /// cannot follow it in the submission ([`ContractError::UploadAfterPass`]).
    pub fn render<'s>(
        &'s mut self,
        target: Target<'s>,
        load: Load,
        area: PxRect,
        inputs: &[Input<'s>],
    ) -> Result<RenderPass<'s>, GpuError> {
        self.begin_pass(target, load, area, inputs, Step::Pass)
    }

    /// Starts a render pass that is the recording's `step` ([`Step::Pass`] or
    /// [`Step::PassBeforeUploads`]).
    fn begin_pass<'s>(
        &'s mut self,
        target: Target<'s>,
        load: Load,
        area: PxRect,
        inputs: &[Input<'s>],
        step: Step,
    ) -> Result<RenderPass<'s>, GpuError> {
        self.order.admits(step)?;
        let device = self.shared();
        if !target.belongs_to(device) {
            return Err(cross_device(target.device_epoch(), device.epoch));
        }
        if let Some(input) = inputs.iter().find(|i| !i.belongs_to(device)) {
            return Err(cross_device(input.device_epoch(), device.epoch));
        }
        let (size, format, view) = match target {
            Target::Image(image) => {
                if !image.usage().render_target {
                    return Err(missing("render_target"));
                }
                let format = crate::pipeline::vk_image_format(image.format());
                (image.size(), format, image.attachment_view())
            }
            Target::Foreign(foreign) => {
                if foreign.usage() != ForeignUsage::RenderTarget {
                    return Err(missing("render_target"));
                }
                (foreign.size(), foreign.vk_format(), foreign.view())
            }
        };
        device.render_limits().check(size)?;
        if !area.inside(size) {
            return Err(ContractError::OutOfBounds {
                what: "render area",
            }
            .into());
        }
        let views = &mut self.scratch().views;
        views.clear();
        for input in inputs {
            match (input, target) {
                (Input::Image(i), Target::Image(t)) if i.same(t) => {
                    return Err(ContractError::TargetIsInput.into());
                }
                (_, Target::Foreign(t)) if input.foreign().is_some_and(|i| i.same_bo(t)) => {
                    return Err(ContractError::TargetIsInput.into());
                }
                (Input::Image(i), _) if !i.usage().sampled => return Err(missing("sampled")),
                (Input::Foreign(i) | Input::Plane(i, _), _)
                    if i.usage() != ForeignUsage::Sampled =>
                {
                    return Err(missing("sampled"));
                }
                (Input::Foreign(i), _) if i.is_planar() => {
                    return Err(ContractError::PlanarImport.into());
                }
                (Input::Image(i), _) => views.push(i.sampled_view()),
                (Input::Foreign(i), _) => views.push(i.view()),
                (Input::Plane(i, plane), _) => {
                    views.push(
                        i.plane_view(*plane)
                            .ok_or(ContractError::ColorPlane { plane: *plane })?,
                    );
                }
            }
        }
        self.check_aliases(
            inputs
                .iter()
                .filter_map(Input::foreign)
                .map(|i| (i, false))
                .chain(target.foreign().map(|t| (t, true))),
        )?;
        let full = PxRect {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        };
        let contents = if load != Load::Preserve && area == full {
            Contents::Discard
        } else {
            Contents::Preserve
        };
        // The only fallible steps come first, so that an error leaves no pending use
        // without its barrier.
        for input in inputs.iter().filter_map(Input::foreign) {
            if !input.writers_awaited() {
                self.wait_for_implicit_fences(input, Access::Read)?;
            }
        }
        if let Target::Foreign(t) = target
            && !t.users_awaited()
        {
            self.wait_for_implicit_fences(t, Access::Write)?;
        }
        self.end_pass();
        for input in inputs {
            match input {
                Input::Image(i) => self.use_image(i, ImageUse::Sampled, Contents::Preserve),
                Input::Foreign(_) | Input::Plane(_, _) => self.use_foreign(
                    input.foreign().expect("foreign input"),
                    ImageUse::Sampled,
                    Contents::Preserve,
                    false,
                ),
            }
        }
        match target {
            Target::Image(t) => self.use_image(t, ImageUse::ColorAttachment, contents),
            Target::Foreign(t) => self.use_foreign(t, ImageUse::ColorAttachment, contents, true),
        }
        self.record_barriers(&[]);

        let (load_op, clear) = match load {
            Load::Clear(color) => (vk::AttachmentLoadOp::CLEAR, color),
            Load::Preserve => (vk::AttachmentLoadOp::LOAD, [0.0; 4]),
            Load::Discard => (vk::AttachmentLoadOp::DONT_CARE, [0.0; 4]),
        };
        let attachments = [vk::RenderingAttachmentInfo::default()
            .image_view(view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(load_op)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue { float32: clear },
            })];
        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: size.0 as f32,
            height: size.1 as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let shared = &self.device.0;
        let slot = self
            .slot
            .as_mut()
            .expect("a recording submission has its slot");
        let cb = slot.command_buffer;
        let area_vk = area.vk();
        // SAFETY: the command buffer is recording; the view's image is in
        // COLOR_ATTACHMENT_OPTIMAL (barrier above) and the area lies inside it.
        unsafe {
            shared.device.cmd_begin_rendering(
                cb,
                &vk::RenderingInfo::default()
                    .render_area(area_vk)
                    .layer_count(1)
                    .color_attachments(&attachments),
            );
        }
        // SAFETY: the command buffer is recording inside the pass.
        unsafe { shared.device.cmd_set_viewport(cb, 0, &[viewport]) };
        // SAFETY: as above; the scissor is the area, inside the target.
        unsafe { shared.device.cmd_set_scissor(cb, 0, &[area_vk]) };
        self.order = self.order.after(step);
        self.pass_open = true;
        Ok(RenderPass {
            shared,
            cb,
            descriptors: &mut slot.descriptors,
            pending: &mut self.pending,
            keep: &mut self.keep,
            open: &mut self.pass_open,
            target_format: format,
            area,
            inputs: &slot.scratch.views,
            scissor_empty: false,
            bound: None,
            bound_descriptor: None,
            bound_scissor: Some(area_vk),
            _submission: PhantomData,
        })
    }

    /// True if a render pass that writes `image` now would be refused because the
    /// submission uses another import of its buffer object ([`ContractError::AliasedImport`];
    /// see [`Submission::render`]), so that a caller can leave that write out alone.
    pub fn writes_alias(&self, image: &ForeignImage) -> bool {
        self.check_aliases([(image, true)].into_iter()).is_err()
    }

    /// Fills levels 1 and up of `image` from its level 0, each by a linear blit of the level
    /// above it, and leaves every level sampled (ADR-014 addendum M4, 7). Recorded in this
    /// submission after whatever wrote level 0 in it (a render pass, an upload); the image's
    /// tracked use becomes sampled only if the submission succeeds. A pass cannot render to
    /// one level while it samples another ([`ContractError::TargetIsInput`]), which is why
    /// the chain is blitted. An image of one level is only made sampled. An error for an
    /// image of another device or without `sampled` usage.
    pub fn generate_mips(&mut self, image: &Image) -> Result<(), GpuError> {
        if !image.belongs_to(self.shared()) {
            return Err(cross_device(image.device_epoch(), self.shared().epoch));
        }
        if !image.usage().sampled {
            return Err(missing("sampled"));
        }
        self.end_pass();
        let levels = image.mip_levels();
        if levels == 1 {
            self.use_image(image, ImageUse::Sampled, Contents::Preserve);
            self.record_barriers(&[]);
            return Ok(());
        }
        let from = self.pending.usage(image.state());
        self.keep.image(image);
        let handle = image.handle();
        self.record_level_barriers(handle, &barrier::mip_begin(from, levels));
        let corner = |(w, h): (u32, u32)| vk::Offset3D {
            x: i32::try_from(w).unwrap_or(i32::MAX),
            y: i32::try_from(h).unwrap_or(i32::MAX),
            z: 1,
        };
        for blit in mip::blits(image.size(), levels) {
            let regions = [vk::ImageBlit2::default()
                .src_subresource(color_layers(blit.level - 1))
                .src_offsets([vk::Offset3D::default(), corner(blit.src)])
                .dst_subresource(color_layers(blit.level))
                .dst_offsets([vk::Offset3D::default(), corner(blit.dst)])];
            let info = vk::BlitImageInfo2::default()
                .src_image(handle)
                .src_image_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .dst_image(handle)
                .dst_image_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .regions(&regions)
                .filter(vk::Filter::LINEAR);
            // SAFETY: the command buffer is recording outside a render pass (ended above);
            // the image has TRANSFER_SRC and TRANSFER_DST usage and a format that blits
            // linearly (checked when it was created); the source level is in
            // TRANSFER_SRC_OPTIMAL and the destination level in TRANSFER_DST_OPTIMAL (the
            // barriers before), and both regions are whole levels.
            unsafe { self.shared().device.cmd_blit_image2(self.cb(), &info) };
            if blit.level + 1 < levels {
                self.record_level_barriers(handle, &[barrier::mip_level_filled(blit.level)]);
            }
        }
        self.record_level_barriers(handle, &barrier::mip_end(levels));
        self.pending
            .set_usage(image.state(), Some(ImageUse::Sampled));
        Ok(())
    }

    /// Copies `rect` of `src` to host memory, visible to the host once the fence has
    /// signaled. Needs an image of this device with `copy_src` usage and a rectangle inside
    /// the image; a foreign image's buffer object must not be written through another import
    /// in the submission ([`ContractError::AliasedImport`]). A foreign image's pending
    /// writers (its implicit fences) are waited for first, also those of an import whose
    /// writers the caller waits for before it samples it.
    /// The copy is of level 0 of an image with a mip chain.
    pub fn copy_to_host(&mut self, src: Input<'_>, rect: PxRect) -> Result<HostReadback, GpuError> {
        self.copy_level(src, 0, rect)
    }

    /// Copies `rect` of `level` of `image` to host memory, as [`Submission::copy_to_host`]
    /// copies level 0.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn copy_level_to_host(
        &mut self,
        image: &Image,
        level: u32,
        rect: PxRect,
    ) -> Result<HostReadback, GpuError> {
        if level >= image.mip_levels() {
            return Err(ContractError::OutOfBounds { what: "mip level" }.into());
        }
        self.copy_level(Input::Image(image), level, rect)
    }

    /// Copies `rect` of `level` of `src` (a foreign image has level 0 only).
    fn copy_level(
        &mut self,
        src: Input<'_>,
        level: u32,
        rect: PxRect,
    ) -> Result<HostReadback, GpuError> {
        if !src.belongs_to(self.shared()) {
            return Err(cross_device(src.device_epoch(), self.shared().epoch));
        }
        let (size, bpp, image) = match src {
            Input::Image(i) => {
                if !i.usage().copy_src {
                    return Err(missing("copy_src"));
                }
                let size = mip::level_extent(i.size(), level);
                (size, i.format().pixel_bytes(), i.handle())
            }
            Input::Foreign(f) => {
                // A multi-planar import has no TRANSFER_SRC usage (`dmabuf::ImportShape`).
                let bpp = crate::format::pixel_bytes(f.format()).ok_or(missing("copy_src"))?;
                (f.size(), bpp, f.handle())
            }
            Input::Plane(..) => return Err(missing("copy_src")),
        };
        if !rect.inside(size) {
            return Err(ContractError::OutOfBounds {
                what: "copy rectangle",
            }
            .into());
        }
        if let Some(f) = src.foreign() {
            self.check_aliases([(f, false)].into_iter())?;
        }
        let stride = rect.width * bpp;
        let len = usize::try_from(u64::from(stride) * u64::from(rect.height)).map_err(|_| {
            GpuError::OutOfMemory {
                category: crate::memory::MemoryCategory::Readback,
            }
        })?;
        let buffer = HostBuffer::new(&self.device.0, len, HostAccess::Readback)?;
        if let Input::Foreign(f) = src {
            self.wait_for_implicit_fences(f, Access::Read)?;
        }
        self.end_pass();
        match src {
            Input::Image(i) => self.use_image(i, ImageUse::CopySrc, Contents::Preserve),
            Input::Foreign(f) | Input::Plane(f, _) => {
                self.use_foreign(f, ImageUse::CopySrc, Contents::Preserve, false);
            }
        }
        let to = buffer.placement();
        // An earlier readback that has completed may have written the same memory: the barrier
        // orders the two writes on the queue too, in the same dependency as the image's.
        let reused = vk::BufferMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::COPY)
            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .buffer(to.buffer)
            .offset(to.offset)
            .size(to.len);
        self.record_barriers(&[reused]);
        let region = vk::BufferImageCopy::default()
            .buffer_offset(to.offset)
            .image_subresource(color_layers(level))
            .image_offset(vk::Offset3D {
                x: rect.x,
                y: rect.y,
                z: 0,
            })
            .image_extent(vk::Extent3D {
                width: rect.width,
                height: rect.height,
                depth: 1,
            });
        // SAFETY: the command buffer is recording outside a render pass; the image is in
        // TRANSFER_SRC_OPTIMAL (barrier above) and the buffer holds the rectangle.
        unsafe {
            self.shared().device.cmd_copy_image_to_buffer(
                self.cb(),
                image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                to.buffer,
                &[region],
            );
        }
        // Semaphores and fences do not make device writes visible to the host; this
        // barrier does (synchronization validation does not check host accesses).
        let host = vk::BufferMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COPY)
            .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::HOST)
            .dst_access_mask(vk::AccessFlags2::HOST_READ)
            .buffer(to.buffer)
            .offset(to.offset)
            .size(to.len);
        self.record_barriers(&[host]);
        self.pending.touch(buffer.state());
        self.keep.buffers.push(buffer.clone());
        self.readback_bytes += len as u64;
        Ok(HostReadback { buffer, stride })
    }

    fn finish_scanout(&mut self) -> Result<(), GpuError> {
        for i in 0..self.foreign.len() {
            let f = &self.foreign[i];
            if !f.written {
                continue;
            }
            let Some(dst) = f.image.scanout_copy().cloned() else {
                continue;
            };
            let src = f.image.clone();
            self.check_aliases([(&dst, true)].into_iter())?;
            self.wait_for_implicit_fences(&dst, Access::Write)?;
            self.end_pass();
            self.use_foreign(&src, ImageUse::CopySrc, Contents::Preserve, false);
            self.use_foreign(&dst, ImageUse::CopyDst, Contents::Discard, true);
            self.record_barriers(&[]);
            let (width, height) = src.size();
            let region = vk::ImageCopy::default()
                .src_subresource(color_layers(0))
                .dst_subresource(color_layers(0))
                .extent(vk::Extent3D {
                    width,
                    height,
                    depth: 1,
                });
            // SAFETY: staged_scanout creates distinct, equally sized RGB images
            // with identical format and TRANSFER_SRC / TRANSFER_DST usage.
            // Both are acquired above and released by this submission.
            unsafe {
                self.shared().device.cmd_copy_image(
                    self.cb(),
                    src.handle(),
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    dst.handle(),
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &[region],
                );
            }
        }
        Ok(())
    }

    /// Submits the recorded work and returns its completion. On failure, the resource
    /// state is left unchanged. Fails without submitting if a [`Submission::wait_for`]
    /// fence could not be imported.
    pub fn submit(mut self) -> Result<RenderFence, SubmitError> {
        self.finish_scanout().map_err(submit_error)?;
        if let Some(e) = self.wait_error.take() {
            return Err(submit_error(e));
        }
        self.mark(Mark::Finish);
        let shared = self.shared();
        let slot = self
            .slot
            .as_mut()
            .expect("a recording submission has its slot");
        for f in &self.foreign {
            let from = self
                .pending
                .usage(f.image.state())
                .expect("an acquired foreign image has a use");
            let release = barrier::release_foreign(from, shared.queue_family);
            slot.scratch
                .queue_barrier(f.image.handle(), Levels::all(1), &release);
            self.pending.set_usage(f.image.state(), None);
        }
        self.record_barriers(&[]);
        let cb = self.cb();
        // SAFETY: the command buffer is recording and no render pass is open (a dropped
        // pass ended itself, `end_pass` above ended a leaked one).
        unsafe { shared.device.end_command_buffer(cb) }
            .map_err(|e| submit_error(shared.error("vkEndCommandBuffer", e)))?;
        #[cfg(feature = "testing")]
        if shared.injected_loss() {
            return Err(SubmitError::DeviceLost);
        }

        let point = shared.last_submitted().next();
        let desc = submit_plan::describe(&self.own_wait, point, std::mem::take(&mut self.pending));
        let slot = self
            .slot
            .as_mut()
            .expect("a recording submission has its slot");
        let export = slot.export;
        let waits = &mut slot.scratch.waits;
        fill_wait_infos(waits, &self.waits, &desc, shared.timeline);
        let signals = [
            vk::SemaphoreSubmitInfo::default()
                .semaphore(shared.timeline)
                .value(point.get())
                .stage_mask(desc.signal_stages[0]),
            vk::SemaphoreSubmitInfo::default()
                .semaphore(export)
                .stage_mask(desc.signal_stages[1]),
        ];
        let commands = [vk::CommandBufferSubmitInfo::default().command_buffer(cb)];
        let submit = vk::SubmitInfo2::default()
            .wait_semaphore_infos(waits)
            .command_buffer_infos(&commands)
            .signal_semaphore_infos(&signals);
        // SAFETY: every handle belongs to this device (resources of other devices are
        // refused when recorded, `ContractError::WrongDevice`); the binary wait semaphores
        // carry imported payloads, the own timeline wait is for a value that an earlier
        // submission signals, the export semaphore is unsignaled (its slot's last submission
        // has completed and its signal was exported), and the timeline value increases.
        unsafe {
            shared
                .device
                .queue_submit2(shared.queue, &[submit], vk::Fence::null())
        }
        .map_err(|e| submit_error(shared.submit2_error(e)))?;
        let slot = self
            .slot
            .take()
            .expect("a recording submission has its slot");
        desc.succeeded();
        tracing::trace!(target: "koke_gpu::transfers",
            point = point.get(), upload_bytes = self.upload_bytes,
            readback_bytes = self.readback_bytes, foreign_images = self.foreign.len(),
            binary_waits = self.waits.len(), "GPU submission");
        if let (Some(marks), Some(timestamps)) = (self.marks.take(), shared.timestamps()) {
            timestamps.submitted(point, marks);
        }
        for semaphore in self.waits.drain(..) {
            shared.defer(point, Garbage::Semaphore(semaphore));
        }
        self.keep = Keep::default();

        let exported = sync::export_semaphore(shared, slot.export);
        let slot = match exported {
            Ok(_) => Some(slot),
            Err(_) => shared.replace_export(slot, point),
        };
        if let Some(slot) = slot {
            shared.submitted(point, slot);
        } else {
            shared.mark_submitted(point);
        }
        let file = exported.map_err(SubmitError::FenceExport)?;
        let fence = RenderFence::new(shared.id, point, file, &shared.census);
        shared.set_latest_fence(&fence);
        #[cfg(feature = "testing")]
        shared.injected_loss_at(crate::device::LossStage::FenceAttach);
        attach_fence(
            &fence,
            self.foreign.iter().map(|f| (f.image.dmabuf(), f.written)),
        )?;
        Ok(fence)
    }

    /// Queues the barrier that moves `image` to `to`, if it needs one, recorded as a pending
    /// use.
    fn use_image(&mut self, image: &Image, to: ImageUse, contents: Contents) {
        let from = self.pending.usage(image.state());
        self.pending.set_usage(image.state(), Some(to));
        self.keep.image(image);
        if let Some(b) = barrier::transition(from, to, contents) {
            self.scratch()
                .queue_barrier(image.handle(), image.levels(), &b);
        }
    }

    /// Before `access` of a foreign image, waits for its pending implicit fences, once per
    /// image and access in this submission: `EXPORT_SYNC_FILE(WRITE)` (readers and writers)
    /// before a write, `EXPORT_SYNC_FILE(READ)` (writers) before a read.
    fn wait_for_implicit_fences(
        &mut self,
        image: &ForeignImage,
        access: Access,
    ) -> Result<(), GpuError> {
        let covered = self
            .implicit_waits
            .iter()
            .any(|(i, a)| i.same_bo(image) && (*a == access || *a == Access::Write));
        if covered {
            return Ok(());
        }
        let fences = export_sync_file(image.dmabuf(), access).map_err(|e| {
            tracing::error!("DMA_BUF_IOCTL_EXPORT_SYNC_FILE failed: {e}");
            GpuError::Sync(e)
        })?;
        #[cfg(feature = "testing")]
        if self
            .shared()
            .injected_loss_at(crate::device::LossStage::FenceWait)
        {
            self.wait_error.get_or_insert(GpuError::DeviceLost);
        }
        self.wait_for(fences);
        self.implicit_waits.push((image.clone(), access));
        Ok(())
    }

    /// Refuses `uses` (foreign images, and whether each is written) if one of them and
    /// another import of its BO, used by this submission or earlier in `uses`, are not both
    /// only read. Each import is acquired and released on its own, and nothing orders the
    /// acquire of one import against the writes through another.
    fn check_aliases<'i>(
        &self,
        uses: impl Iterator<Item = (&'i ForeignImage, bool)> + Clone,
    ) -> Result<(), ContractError> {
        for (i, (image, written)) in uses.clone().enumerate() {
            let conflicts = |used: &ForeignImage, used_written: bool| {
                used.same_bo(image) && !used.same(image) && (written || used_written)
            };
            let earlier_uses = self.foreign.iter().any(|f| conflicts(&f.image, f.written));
            if earlier_uses || uses.clone().take(i).any(|(u, w)| conflicts(u, w)) {
                return Err(ContractError::AliasedImport);
            }
        }
        Ok(())
    }

    /// Queues the barrier that moves a foreign image to `to`: an acquire from the foreign
    /// queue family on its first use in this submission, a local transition (if it needs one)
    /// after that. The first use also waits for the BO's pending last use on the device's own
    /// timeline, and makes this submission the BO's last use.
    /// `write` marks it as rendered to, so that it gets the write fence after the submit.
    fn use_foreign(&mut self, image: &ForeignImage, to: ImageUse, contents: Contents, write: bool) {
        let barrier = match self.foreign.iter().position(|f| f.image.same(image)) {
            Some(i) => {
                self.foreign[i].written |= write;
                let from = self.pending.usage(image.state());
                barrier::transition(from, to, contents)
            }
            None => {
                // After a device loss nothing runs any more; waiting is harmless.
                let completed = self.shared().completed().unwrap_or(GpuPoint::ZERO);
                self.own_wait.after(image.bo_state().last_use(), completed);
                self.pending.touch(image.bo_state());
                self.foreign.push(ForeignUse {
                    image: image.clone(),
                    written: write,
                });
                Some(barrier::acquire_foreign(
                    ForeignAcquire {
                        contents,
                        usage: to,
                    },
                    self.shared().queue_family,
                ))
            }
        };
        self.pending.set_usage(image.state(), Some(to));
        if let Some(b) = barrier {
            // An import is a single level.
            self.scratch()
                .queue_barrier(image.handle(), Levels::all(1), &b);
        }
    }

    /// Records `barriers` of the levels of `image`, as one dependency.
    fn record_level_barriers(&mut self, image: vk::Image, barriers: &[(Levels, BarrierDesc)]) {
        for (levels, b) in barriers {
            self.scratch().queue_barrier(image, *levels, b);
        }
        self.record_barriers(&[]);
    }

    /// Records the queued image barriers and `buffers` as one dependency, if there are any.
    fn record_barriers(&mut self, buffers: &[vk::BufferMemoryBarrier2<'_>]) {
        let device = &self.shared().device;
        let slot = self
            .slot
            .as_mut()
            .expect("a recording submission has its slot");
        let images = &mut slot.scratch.barriers;
        if images.is_empty() && buffers.is_empty() {
            return;
        }
        let info = vk::DependencyInfo::default()
            .image_memory_barriers(images)
            .buffer_memory_barriers(buffers);
        // SAFETY: the command buffer is recording outside a render pass, and the barriers
        // name images and buffers of this device that the submission keeps alive.
        unsafe { device.cmd_pipeline_barrier2(slot.command_buffer, &info) };
        images.clear();
    }
}

impl Drop for Submission<'_> {
    fn drop(&mut self) {
        let shared = self.shared();
        shared.set_recording(false);
        if let Some(slot) = self.slot.take() {
            shared.give_back_slot(slot);
        }
        let point = shared.last_submitted();
        for semaphore in self.waits.drain(..) {
            shared.defer(point, Garbage::Semaphore(semaphore));
        }
    }
}

/// Pixels copied into staging memory for one image, waiting to be recorded into a
/// submission of the image's device ([`Submission::record_upload`]). Clones share the
/// staging memory, which is freed when the last clone is dropped and the last submission
/// that copies from it has completed; so a clone can be recorded again after a submission
/// that failed.
#[derive(Clone, Debug)]
pub struct StagedUpload {
    dst: Image,
    buffer: HostBuffer,
    /// From offsets in the Vulkan buffer that holds `buffer`.
    regions: Vec<vk::BufferImageCopy>,
}

/// Staging memory for one upload into an image, which its caller fills row by row
/// ([`rows`](Self::rows)) straight from the source, then stages ([`staged`](Self::staged))
/// for a submission to record. Dropped unstaged, the memory goes back to its device.
#[derive(Debug)]
pub struct UploadStaging {
    dst: Image,
    buffer: HostBuffer,
    layout: UploadLayout,
    /// Every row was handed out since the last call of `rows`.
    filled: bool,
}

impl UploadStaging {
    /// The rows to fill, in order: each rectangle's rows from the top, each the
    /// rectangle's width of pixels of the image's format. Each must be filled: the memory may
    /// hold another upload's bytes. Never panics.
    pub fn rows(&mut self) -> StagingRows<'_> {
        let len = self.layout.len();
        let bytes = self.buffer.write();
        let bytes = bytes.get_mut(..len).unwrap_or_default();
        self.layout.rows(bytes, &mut self.filled)
    }

    /// [`rows`](Self::rows) for a source of the whole image whose rows start `stride` bytes
    /// apart: the rows that such a source holds without gaps come in one piece, so that one
    /// copy fills them. Those are a rectangle's from column 0 whose width is the whole
    /// stride.
    pub fn rows_from(&mut self, stride: u32) -> StagingRows<'_> {
        let len = self.layout.len();
        let bytes = self.buffer.write();
        let bytes = bytes.get_mut(..len).unwrap_or_default();
        self.layout
            .rows_from(stride as usize, bytes, &mut self.filled)
    }

    /// The bytes of every row.
    pub fn len(&self) -> usize {
        self.layout.len()
    }

    /// True for an upload of no bytes, which never exists ([`GpuDevice::upload_staging`]
    /// is `None` for it).
    ///
    /// [`GpuDevice::upload_staging`]: crate::GpuDevice::upload_staging
    pub fn is_empty(&self) -> bool {
        self.layout.len() == 0
    }

    /// The filled memory as an upload to record. [`ContractError::UnfilledStaging`] unless
    /// the last [`rows`](Self::rows) handed out every row.
    pub fn staged(self) -> Result<StagedUpload, GpuError> {
        if !self.filled {
            return Err(ContractError::UnfilledStaging.into());
        }
        self.buffer.flush()?;
        let base = self.buffer.placement().offset;
        let regions = self
            .layout
            .placed()
            .iter()
            .map(|p| {
                vk::BufferImageCopy::default()
                    .buffer_offset(base + p.offset)
                    .image_subresource(color_layers(0))
                    .image_offset(vk::Offset3D {
                        x: p.rect.x,
                        y: p.rect.y,
                        z: 0,
                    })
                    .image_extent(vk::Extent3D {
                        width: p.rect.width,
                        height: p.rect.height,
                        depth: 1,
                    })
            })
            .collect();
        Ok(StagedUpload {
            dst: self.dst,
            buffer: self.buffer,
            regions,
        })
    }
}

/// Staging memory for `rects` of `dst` ([`GpuDevice::upload_staging`]), or `None` if every
/// rectangle is empty. The rectangles become the regions of one copy, so they must not
/// overlap.
///
/// [`GpuDevice::upload_staging`]: crate::GpuDevice::upload_staging
pub(crate) fn upload_staging(
    shared: &Rc<DeviceShared>,
    dst: &Image,
    rects: &[PxRect],
) -> Result<Option<UploadStaging>, GpuError> {
    if !dst.belongs_to(shared) {
        return Err(cross_device(dst.device_epoch(), shared.epoch));
    }
    if !dst.usage().upload_dst {
        return Err(missing("upload_dst"));
    }
    let nonempty;
    let rects = if rects.iter().any(|r| r.width == 0 || r.height == 0) {
        nonempty = rects
            .iter()
            .filter(|r| r.width > 0 && r.height > 0)
            .copied()
            .collect::<Vec<_>>();
        nonempty.as_slice()
    } else {
        rects
    };
    for (i, r) in rects.iter().enumerate() {
        if !r.inside(dst.size()) {
            return Err(ContractError::OutOfBounds {
                what: "upload rectangle",
            }
            .into());
        }
        if rects[..i]
            .iter()
            .any(|before| r.intersect(before).is_some())
        {
            return Err(ContractError::OverlappingRegions.into());
        }
    }
    if rects.is_empty() {
        return Ok(None);
    }
    let layout =
        UploadLayout::new(rects, dst.format().pixel_bytes()).ok_or(GpuError::OutOfMemory {
            category: crate::memory::MemoryCategory::Staging,
        })?;
    let buffer = HostBuffer::new(shared, layout.len(), HostAccess::Staging)?;
    Ok(Some(UploadStaging {
        dst: dst.clone(),
        buffer,
        layout,
        filled: false,
    }))
}

/// Copies `rects` of `src` (rows of `stride` bytes) into staging memory for `dst`
/// ([`upload_staging`]), or `None` if every rectangle is empty.
pub(crate) fn stage_upload(
    shared: &Rc<DeviceShared>,
    dst: &Image,
    rects: &[PxRect],
    src: &[u8],
    stride: u32,
) -> Result<Option<StagedUpload>, GpuError> {
    let bpp = u64::from(dst.format().pixel_bytes());
    let row_bytes = u64::from(stride);
    if row_bytes < u64::from(dst.size().0) * bpp {
        return Err(ContractError::OutOfBounds {
            what: "upload stride",
        }
        .into());
    }
    let Some(mut staging) = upload_staging(shared, dst, rects)? else {
        return Ok(None);
    };
    let in_src = |y: u32, x: u32, len: usize| {
        let start = u64::from(y) * row_bytes + u64::from(x) * bpp;
        let end = start + len as u64;
        (end <= src.len() as u64).then_some(start as usize..end as usize)
    };
    for row in staging.rows_from(stride) {
        let from = in_src(row.y, row.x, row.bytes.len()).ok_or(ContractError::OutOfBounds {
            what: "upload source",
        })?;
        row.bytes.copy_from_slice(&src[from]);
    }
    staging.staged().map(Some)
}

fn missing(needed: &'static str) -> GpuError {
    ContractError::MissingUsage { needed }.into()
}

fn submit_error(e: GpuError) -> SubmitError {
    match e {
        GpuError::DeviceLost => SubmitError::DeviceLost,
        e => SubmitError::Gpu(e),
    }
}

fn color_layers(level: u32) -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .mip_level(level)
        .base_array_layer(0)
        .layer_count(1)
}

/// A render pass. Ends when dropped.
#[derive(Debug)]
pub struct RenderPass<'s> {
    shared: &'s DeviceShared,
    cb: vk::CommandBuffer,
    descriptors: &'s mut DescriptorArena,
    pending: &'s mut PendingState,
    keep: &'s mut Keep,
    /// The submission's `pass_open`, cleared when the pass ends.
    open: &'s mut bool,
    target_format: vk::Format,
    area: PxRect,
    /// The sampled views of the pass inputs.
    inputs: &'s [vk::ImageView],
    scissor_empty: bool,
    bound: Option<vk::Pipeline>,
    bound_descriptor: Option<vk::DescriptorSet>,
    bound_scissor: Option<vk::Rect2D>,
    _submission: PhantomData<&'s mut ()>,
}

impl RenderPass<'_> {
    /// Limits the following draws to `r` clamped to the pass area. An empty intersection
    /// makes the following draws draw nothing.
    pub fn scissor(&mut self, r: PxRect) {
        match r.intersect(&self.area) {
            Some(clamped) => {
                let vk_rect = clamped.vk();
                self.scissor_empty = false;
                if self.bound_scissor != Some(vk_rect) {
                    // SAFETY: the command buffer is recording inside the pass; the rectangle
                    // lies inside the area.
                    unsafe {
                        self.shared.device.cmd_set_scissor(self.cb, 0, &[vk_rect]);
                    }
                    self.bound_scissor = Some(vk_rect);
                }
            }
            None => self.scissor_empty = true,
        }
    }

    /// Draws with `p`, push constants `push` and the optional texture of sampler binding 0
    /// (index into the pass inputs, filter): [`RenderPass::draw_textures`] without a texture
    /// at binding 1.
    pub fn draw(
        &mut self,
        p: &Pipeline,
        push: &[u8],
        texture: Option<(usize, Filter)>,
    ) -> Result<(), GpuError> {
        self.draw_textures(p, push, [texture, None])
    }

    /// Draws with `p`, push constants `push` and a texture for each sampler binding the
    /// pipeline samples. An error if the pipeline belongs to another device, `push` is longer
    /// than the pipeline declares, a texture is given for a binding the pipeline does not
    /// sample ([`ContractError::UndeclaredTexture`]), missing for one it samples
    /// ([`ContractError::MissingTexture`]) or out of range, or the pipeline's target format
    /// differs from the target's.
    pub fn draw_textures(
        &mut self,
        p: &Pipeline,
        push: &[u8],
        textures: Textures,
    ) -> Result<(), GpuError> {
        let already_bound = self.bound == Some(p.handle());
        if !already_bound && !p.belongs_to(self.shared) {
            return Err(cross_device(p.device_epoch(), self.shared.epoch));
        }
        let interface = p.interface();
        if push.len() > interface.push_bytes as usize {
            return Err(ContractError::PushConstantsTooLarge {
                max: interface.push_bytes,
                got: push.len(),
            }
            .into());
        }
        let mut bound_textures = [None; SAMPLER_BINDINGS];
        let has_samples = interface.samples != [false; SAMPLER_BINDINGS];
        if has_samples {
            for (binding, (texture, samples)) in
                textures.into_iter().zip(interface.samples).enumerate()
            {
                bound_textures[binding] = match (texture, samples) {
                    (Some(_), false) => return Err(ContractError::UndeclaredTexture.into()),
                    (None, true) => return Err(ContractError::MissingTexture.into()),
                    (None, false) => None,
                    (Some((index, filter)), true) => {
                        let view = *self.inputs.get(index).ok_or(ContractError::OutOfBounds {
                            what: "texture index",
                        })?;
                        Some((view, filter))
                    }
                };
            }
        } else if textures.iter().any(Option::is_some) {
            return Err(ContractError::UndeclaredTexture.into());
        }
        if !already_bound && p.target_format() != self.target_format {
            return Err(ContractError::FormatMismatch.into());
        }
        if !already_bound {
            self.pending.touch(p.state());
            self.keep.pipeline(p);
        }
        if self.scissor_empty {
            return Ok(());
        }
        let device = &self.shared.device;
        if !already_bound {
            // SAFETY: the command buffer is recording inside a pass whose attachment format
            // is the pipeline's (checked above).
            unsafe {
                device.cmd_bind_pipeline(self.cb, vk::PipelineBindPoint::GRAPHICS, p.handle());
            }
            self.bound = Some(p.handle());
        }
        if interface.push_bytes > 0 {
            let len = (interface.push_bytes as usize).next_multiple_of(4);
            let mut padded;
            let bytes = if push.len() == len {
                push
            } else {
                // What a shorter push leaves out is zero, not what an earlier draw pushed.
                padded = [0u8; MAX_PUSH_BYTES as usize];
                padded[..push.len()].copy_from_slice(push);
                &padded[..len]
            };
            // SAFETY: the range lies inside the shared layout's 256 bytes and the stages
            // are the layout's.
            unsafe {
                device.cmd_push_constants(
                    self.cb,
                    self.shared.layout.layout,
                    SharedLayout::STAGES,
                    0,
                    bytes,
                );
            }
        }
        if has_samples {
            let set = self
                .descriptors
                .get_or_create(self.shared, bound_textures)?;
            if self.bound_descriptor != Some(set) {
                // SAFETY: `set` was allocated and updated from `shared.layout.set_layout` for
                // this submission's views (all in SHADER_READ_ONLY_OPTIMAL via pass barriers).
                unsafe {
                    device.cmd_bind_descriptor_sets(
                        self.cb,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.shared.layout.layout,
                        0,
                        &[set],
                        &[],
                    );
                }
                self.bound_descriptor = Some(set);
            }
        }
        // SAFETY: a pipeline, its push constants and descriptor, the viewport and the
        // scissor are set; the pipeline binds no vertex buffers.
        unsafe { device.cmd_draw(self.cb, p.vertices(), 1, 0, 0) };
        Ok(())
    }
}

impl Drop for RenderPass<'_> {
    fn drop(&mut self) {
        // SAFETY: the pass began in `Submission::render` on this command buffer, and the
        // submission cannot record while this pass borrows it.
        unsafe { self.shared.device.cmd_end_rendering(self.cb) };
        *self.open = false;
    }
}

/// Pixels copied to host memory by [`Submission::copy_to_host`].
#[derive(Debug)]
pub struct HostReadback {
    buffer: HostBuffer,
    stride: u32,
}

impl HostReadback {
    /// The pixels, or `None` before the submission has completed.
    pub fn bytes(&self) -> Option<&[u8]> {
        self.buffer.read_completed()
    }

    /// The row pitch of [`HostReadback::bytes`].
    pub fn stride(&self) -> u32 {
        self.stride
    }
}

/// Attaches the completion `fence` of a submission to the dma-bufs it used, each given with
/// whether the submission wrote it: a write fence to the written ones, a read fence to the
/// others. A fence the driver exported as already signalled has no sync_file: then nothing
/// is attached, which is logged at debug.
fn attach_fence<'a>(
    fence: &RenderFence,
    used: impl IntoIterator<Item = (BorrowedFd<'a>, bool)>,
) -> Result<(), SubmitError> {
    let Some(file) = fence.file() else {
        let mut used = used.into_iter().peekable();
        if used.peek().is_some() {
            tracing::debug!(
                point = fence.point().get(),
                dmabufs = used.count(),
                "the completion fence was exported as signalled; attached no implicit fence"
            );
        }
        return Ok(());
    };
    let mut write_error = None;
    for (dmabuf, written) in used {
        let access = if written { Access::Write } else { Access::Read };
        if let Err(e) = import_sync_file(dmabuf, access, file) {
            if written {
                write_error.get_or_insert(e);
            } else {
                tracing::warn!("cannot attach a read fence to a sampled dmabuf: {e}");
            }
        }
    }
    write_error.map_or(Ok(()), |e| Err(SubmitError::FenceAttach(e)))
}

/// Fills `waits` with the semaphore waits of a submission described by `desc`: each imported
/// binary semaphore of `binary`, then the device's own `timeline` at the point of
/// `desc.own_wait`, if any.
fn fill_wait_infos(
    waits: &mut Vec<vk::SemaphoreSubmitInfo<'static>>,
    binary: &[vk::Semaphore],
    desc: &submit_plan::SubmitDesc,
    timeline: vk::Semaphore,
) {
    waits.clear();
    waits.extend(binary.iter().map(|&semaphore| {
        vk::SemaphoreSubmitInfo::default()
            .semaphore(semaphore)
            .stage_mask(desc.wait_stage)
    }));
    waits.extend(desc.own_wait.map(|(own, stage)| {
        vk::SemaphoreSubmitInfo::default()
            .semaphore(timeline)
            .value(own.get())
            .stage_mask(stage)
    }));
}

#[cfg(test)]
mod tests {
    use std::io;
    use std::os::fd::{AsFd, OwnedFd};
    use std::sync::{Arc, Mutex};

    use ash::vk;
    use ash::vk::Handle;
    use koke_resource::census::Census;
    use koke_resource::retire::GpuPoint;

    use super::{attach_fence, cross_device, fill_wait_infos};
    use crate::DeviceEpoch;
    use crate::device::DeviceId;
    use crate::error::{ContractError, GpuError, SubmitError, SyncError};
    use crate::submit_plan::{self, OwnWait, PendingState};
    use crate::sync::{RenderFence, SyncFile};

    /// Runs `f` with a subscriber that formats this thread's events at debug and above, and
    /// returns what it wrote.
    fn debug_log<R>(f: impl FnOnce() -> R) -> (R, String) {
        let written = Arc::new(Mutex::new(Vec::new()));
        let writer = {
            let written = Arc::clone(&written);
            move || LogWriter(Arc::clone(&written))
        };
        let subscriber = tracing_subscriber::fmt()
            .with_writer(writer)
            .with_max_level(tracing::Level::DEBUG)
            .with_ansi(false)
            .finish();
        let result = tracing::subscriber::with_default(subscriber, f);
        let text = written.lock().expect("the log").clone();
        (result, String::from_utf8(text).expect("a UTF-8 log"))
    }

    struct LogWriter(Arc<Mutex<Vec<u8>>>);

    impl io::Write for LogWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().expect("the log").extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A pipe's read end: not a dma-buf, so an attach that reaches the ioctl fails.
    fn not_a_dmabuf() -> (OwnedFd, io::PipeWriter) {
        let (reader, writer) = io::pipe().expect("a pipe");
        (OwnedFd::from(reader), writer)
    }

    #[test]
    fn a_fence_exported_as_signalled_attaches_nothing_and_says_so() {
        let census = Census::default();
        let fence = RenderFence::new(DeviceId::unique(), GpuPoint::new(5), None, &census);
        let (target, _target_writer) = not_a_dmabuf();

        let (attached, log) = debug_log(|| attach_fence(&fence, [(target.as_fd(), true)]));

        assert!(attached.is_ok(), "{attached:?}");
        let skip: Vec<&str> = log
            .lines()
            .filter(|l| l.contains("attached no implicit fence"))
            .collect();
        assert_eq!(skip.len(), 1, "{log}");
        assert!(
            skip[0].contains(" DEBUG ") && skip[0].contains("point=5 dmabufs=1"),
            "{log}"
        );
    }

    #[test]
    fn a_submission_without_dmabufs_logs_no_skipped_attach() {
        let census = Census::default();
        let fence = RenderFence::new(DeviceId::unique(), GpuPoint::new(5), None, &census);

        let (attached, log) = debug_log(|| attach_fence(&fence, []));

        assert!(attached.is_ok(), "{attached:?}");
        assert!(log.is_empty(), "{log}");
    }

    #[test]
    fn a_pending_fence_is_attached_to_every_dmabuf() {
        let census = Census::default();
        let (fence_file, _fence_writer) = io::pipe().expect("a pipe");
        let fence = RenderFence::new(
            DeviceId::unique(),
            GpuPoint::new(6),
            Some(SyncFile::from_fd(OwnedFd::from(fence_file))),
            &census,
        );
        let (target, _target_writer) = not_a_dmabuf();

        let (attached, log) = debug_log(|| attach_fence(&fence, [(target.as_fd(), true)]));

        assert!(
            matches!(attached, Err(SubmitError::FenceAttach(SyncError::Ioctl(_)))),
            "the write fence reaches IMPORT_SYNC_FILE: {attached:?}"
        );
        assert!(!log.contains("attached no implicit fence"), "{log}");
    }

    /// GPU-3: the own timeline wait that the plan describes reaches the submitted waits.
    #[test]
    fn own_timeline_wait_is_submitted() {
        let first = GpuPoint::new(1);
        let point = GpuPoint::new(2);
        let binary = [vk::Semaphore::from_raw(7)];
        let timeline = vk::Semaphore::from_raw(9);
        let mut own = OwnWait::default();
        own.after(first, GpuPoint::new(0));
        let desc = submit_plan::describe(&own, point, PendingState::default());

        // What the slot's last submission waited for is not waited for again.
        let mut waits = vec![vk::SemaphoreSubmitInfo::default(); 3];
        fill_wait_infos(&mut waits, &binary, &desc, timeline);

        let (own_point, stage) = desc.own_wait.expect("an own wait");
        assert_eq!(own_point, first);
        assert_eq!(waits.len(), 2, "the binary wait and the own wait");
        assert_eq!(
            (waits[0].semaphore, waits[0].stage_mask),
            (binary[0], desc.wait_stage)
        );
        assert_eq!(
            (waits[1].semaphore, waits[1].value, waits[1].stage_mask),
            (timeline, first.get(), stage)
        );
        assert_eq!(stage, vk::PipelineStageFlags2::ALL_COMMANDS);
    }

    #[test]
    fn no_own_wait_submits_only_the_binary_waits() {
        let binary = [vk::Semaphore::from_raw(7)];
        let desc = submit_plan::describe(
            &OwnWait::default(),
            GpuPoint::new(1),
            PendingState::default(),
        );

        let mut waits = Vec::new();
        fill_wait_infos(&mut waits, &binary, &desc, vk::Semaphore::from_raw(9));

        assert_eq!(waits.len(), 1);
        assert_eq!(waits[0].semaphore, binary[0]);
    }

    /// A resource of another generation is `StaleDevice`; one of a device of the same
    /// generation (two devices opened independently) is `WrongDevice` (ADR-021).
    #[test]
    fn a_cross_device_use_tells_a_stale_generation_from_another_device() {
        let device = DeviceEpoch::new(2);
        assert!(matches!(
            cross_device(DeviceEpoch::new(1), device),
            GpuError::StaleDevice
        ));
        assert!(matches!(
            cross_device(DeviceEpoch::new(3), device),
            GpuError::StaleDevice
        ));
        assert!(matches!(
            cross_device(device, device),
            GpuError::Contract(ContractError::WrongDevice)
        ));
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests;

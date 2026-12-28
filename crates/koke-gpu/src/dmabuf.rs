// SPDX-License-Identifier: GPL-3.0-or-later
//! Importing dmabufs as render targets or sampled textures.
//!
//! An import is a `DRM_FORMAT_MODIFIER` image with the explicit plane layout of the
//! dmabuf, bound to a dedicated import of a dup of its fd, with the views of its use: one
//! view of an RGB image, or one view per color plane of a YCbCr image (NV12, P010; the shader
//! path of ADR-029 decision 29), created `MUTABLE_FORMAT` with the plane views' formats. It
//! also keeps a dup of the fd for the implicit sync ioctls. Each image binds one BO. Linear NV12
//! from Firefox on Apple GPUs can use two separate images, each with its own fences,
//! state and lifetime; no Vulkan DISJOINT binding or CPU copy is required.
//!
//! The fds and the layout are checked before Vulkan sees them (it takes them as valid): each
//! fd must be a dma-buf and the layout must fit the format,
//! the modifier and the BO ([`layout`]). A 4:2:0 dmabuf of odd size is imported as an image
//! of even extent whose top-left part is the picture ([`ForeignImage::extent`]). Every import of one BO shares the BO's state, so the
//! last use of a BO is known whichever import used it; the layout of each import's image is
//! its own.

#[cfg(all(test, feature = "gpu-tests"))]
mod extent_probe;
mod layout;
pub(crate) mod split_nv12;
pub(crate) mod sync;

use std::os::fd::{AsRawFd, BorrowedFd, IntoRawFd, OwnedFd};
use std::rc::Rc;

use ash::vk;
use koke_resource::census::Tracked;

use crate::barrier::Levels;
use crate::device::{DeviceShared, Garbage};
use crate::error::{ContractError, GpuError, ImportError};
use crate::format::{self, FormatTable, Fourcc, Modifier, ModifierInfo, SamplePath};
use crate::image::{create_view, opaque_alpha};
use crate::memory::{MemoryCategory, census_keys};
use crate::submit_plan::ResourceState;
use layout::PlaneSpan;

/// One memory plane of a dmabuf.
#[derive(Copy, Clone, Debug)]
pub struct DmabufPlane<'a> {
    /// The dmabuf fd of the plane. All planes of one Vulkan image share a BO.
    pub fd: BorrowedFd<'a>,
    /// The byte offset of the plane.
    pub offset: u32,
    /// The row pitch of the plane in bytes.
    pub stride: u32,
}

/// A dmabuf to import.
#[derive(Copy, Clone, Debug)]
pub struct DmabufDesc<'a> {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The pixel format.
    pub format: Fourcc,
    /// The explicit modifier.
    pub modifier: Modifier,
    /// The memory planes, one per plane of the modifier.
    pub planes: &'a [DmabufPlane<'a>],
}

impl DmabufDesc<'_> {
    /// `NotDmabuf` if a plane fd is not a dma-buf: what a client's buffer must be before
    /// anything else of it is judged (an import checks it first too).
    pub fn check_fds(&self) -> Result<(), ImportError> {
        if self.planes.iter().all(|p| is_dmabuf(p.fd)) {
            Ok(())
        } else {
            Err(ImportError::NotDmabuf)
        }
    }
}

/// What an imported dmabuf is used for; each use gets its own image view.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ForeignUsage {
    /// Rendered to (identity swizzle).
    RenderTarget,
    /// Sampled (alpha forced to one for X formats).
    Sampled,
}

impl ForeignUsage {
    /// The image usage of an RGB import. Both uses can be copied to the host
    /// (`Submission::copy_to_host`), and the format table is queried with these same flags.
    fn vk(self) -> vk::ImageUsageFlags {
        match self {
            ForeignUsage::RenderTarget => {
                vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC
            }
            ForeignUsage::Sampled => {
                vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC
            }
        }
    }

    /// The format features that the modifier must have for this use of an RGB format.
    fn features(self) -> vk::FormatFeatureFlags {
        match self {
            ForeignUsage::RenderTarget => {
                vk::FormatFeatureFlags::COLOR_ATTACHMENT
                    | vk::FormatFeatureFlags::COLOR_ATTACHMENT_BLEND
                    | vk::FormatFeatureFlags::TRANSFER_SRC
            }
            ForeignUsage::Sampled => {
                vk::FormatFeatureFlags::SAMPLED_IMAGE
                    | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR
                    | vk::FormatFeatureFlags::TRANSFER_SRC
            }
        }
    }

    fn category(self) -> MemoryCategory {
        match self {
            ForeignUsage::RenderTarget => MemoryCategory::ForeignTarget,
            ForeignUsage::Sampled => MemoryCategory::ImportedDmabuf,
        }
    }
}

/// How the imports of a format are created for one use. The format table's query and the
/// import pass the same values, so that what the table lists is what imports create (PR-13).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ImportShape {
    pub(crate) format: vk::Format,
    pub(crate) flags: vk::ImageCreateFlags,
    pub(crate) usage: vk::ImageUsageFlags,
    /// The formats of the image's views (`VkImageFormatListCreateInfo`) of a
    /// `MUTABLE_FORMAT` image; empty for an image viewed in its own format.
    pub(crate) view_formats: Vec<vk::Format>,
}

impl ImportShape {
    /// The shape of the imports of `f` for `usage`, or `None` if koke-gpu does not import
    /// `f` for it. A YCbCr image is sampled only, through views of its planes that need no
    /// usage of the multi-planar format itself (`EXTENDED_USAGE`); its plane views have no
    /// `TRANSFER_SRC` on ANV (m5b Y0a), so it is not copied to the host.
    pub(crate) fn of(f: Fourcc, usage: ForeignUsage) -> Option<Self> {
        let format = format::vk_format(f)?;
        match (FormatTable::sample_path(f)?, usage) {
            (SamplePath::Rgb, usage) => Some(Self {
                format,
                flags: vk::ImageCreateFlags::empty(),
                usage: usage.vk(),
                view_formats: Vec::new(),
            }),
            (SamplePath::Planes(_), ForeignUsage::Sampled) => Some(Self {
                format,
                flags: vk::ImageCreateFlags::MUTABLE_FORMAT | vk::ImageCreateFlags::EXTENDED_USAGE,
                usage: vk::ImageUsageFlags::SAMPLED,
                view_formats: std::iter::once(format)
                    .chain(format::color_planes(f).iter().map(|p| p.view))
                    .collect(),
            }),
            (SamplePath::Planes(_), ForeignUsage::RenderTarget) => None,
        }
    }

    /// The shape of the import that fills a YCbCr dmabuf the device exported
    /// ([`import_for_fill`]): the sampled shape that can also be copied to (every YCbCr
    /// modifier of ANV has `TRANSFER_DST`, m5b Y0a). `None` for RGB, which uses
    /// [`fill_rgb_of`](Self::fill_rgb_of) when sample-only.
    pub(crate) fn fill_of(f: Fourcc) -> Option<Self> {
        let mut shape = Self::of(f, ForeignUsage::Sampled)?;
        if shape.view_formats.is_empty() {
            return None;
        }
        shape.usage |= vk::ImageUsageFlags::TRANSFER_DST;
        Some(shape)
    }

    /// The shape of the import that fills a sample-only RGB dmabuf the device exported
    /// ([`import_rgb_for_fill`]): the sampled shape with `TRANSFER_DST`, used when the
    /// driver does not support `COLOR_ATTACHMENT` for the modifier (e.g. `LINEAR` on NVIDIA).
    pub(crate) fn fill_rgb_of(f: Fourcc) -> Option<Self> {
        if !matches!(FormatTable::sample_path(f), Some(SamplePath::Rgb)) {
            return None;
        }
        let mut shape = Self::of(f, ForeignUsage::Sampled)?;
        shape.usage |= vk::ImageUsageFlags::TRANSFER_DST;
        Some(shape)
    }
}

/// An imported dmabuf. Cheap to clone; not `Send`.
#[derive(Clone, Debug)]
pub struct ForeignImage(Rc<ForeignImageInner>);

#[derive(Debug)]
struct ForeignImageInner {
    /// Only present on the luma image of a two-BO linear NV12 import.
    chroma: Option<ForeignImage>,
    shared: Rc<DeviceShared>,
    bo: BoId,
    image: vk::Image,
    /// The view of an RGB import, or one view per color plane of a YCbCr one.
    views: Vec<vk::ImageView>,
    memory: vk::DeviceMemory,
    /// A dup of the dmabuf fd for the sync ioctls.
    dmabuf: Option<OwnedFd>,
    size: (u32, u32),
    /// The image extent includes chroma alignment and verified decoder padding.
    extent: (u32, u32),
    format: Fourcc,
    modifier: Modifier,
    usage: ForeignUsage,
    /// The caller waits for what a use of the import waits for, and the BO's owner does not
    /// use it meanwhile: a sampled import's pending writers
    /// (`GpuDevice::import_awaited_dmabuf`), a render target's pending readers and writers
    /// (`GpuDevice::import_awaited_target`).
    awaited: bool,
    vk_format: vk::Format,
    /// The state of this import's image: its layout within a submission and its last use.
    state: Rc<ResourceState>,
    /// The last use of the BO, through any import (`DeviceShared::foreign_bo_state`).
    bo_state: Rc<ResourceState>,
    counted: Option<Tracked>,
    /// The plane views, each counted as `gpu.image.plane_views`.
    plane_views_counted: Vec<Tracked>,
    /// Created to be copied to: the import that fills a YCbCr dmabuf ([`import_for_fill`]).
    fillable: bool,
    scanout_copy: Option<ForeignImage>,
}

/// The identity of a dma-buf buffer object: the (st_dev, st_ino) of its fds.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BoId {
    dev: u64,
    ino: u64,
}

/// The BO that every plane of a dmabuf lies in, and its size in bytes.
#[derive(Copy, Clone, Debug)]
struct PlaneBo {
    id: BoId,
    size: u64,
}

/// `DMA_BUF_MAGIC` (`linux/magic.h`): the file system type of dma-buf fds.
const DMA_BUF_MAGIC: u64 = 0x444d_4142;

impl ForeignImage {
    /// The size in pixels (width, height): the client's picture.
    pub fn size(&self) -> (u32, u32) {
        self.0.size
    }

    /// The extent of the image in texels (width, height): [`size`](Self::size), or for a
    /// 4:2:0 dmabuf of odd width or height that side rounded up to even (Vulkan's 4:2:0
    /// images have even extents). The added column or row is not the picture's; texture
    /// coordinates are fractions of this extent. A decoder's padded NVIDIA
    /// allocation can also extend beyond the picture vertically.
    pub fn extent(&self) -> (u32, u32) {
        self.0.extent
    }

    /// The pixel format.
    pub fn format(&self) -> Fourcc {
        self.0.format
    }

    /// The modifier.
    pub fn modifier(&self) -> Modifier {
        self.0.modifier
    }

    pub(crate) fn handle(&self) -> vk::Image {
        self.0.image
    }

    /// The view of an RGB import's use.
    ///
    /// # Panics
    /// If the import is multi-planar ([`ForeignImage::is_planar`]); its planes have a view
    /// each ([`ForeignImage::plane_view`]).
    pub(crate) fn view(&self) -> vk::ImageView {
        assert!(
            !self.is_planar(),
            "a multi-planar import has plane views only"
        );
        self.0.views[0]
    }

    /// True if the import is a YCbCr image sampled through one view per color plane.
    pub(crate) fn is_planar(&self) -> bool {
        matches!(
            FormatTable::sample_path(self.0.format),
            Some(SamplePath::Planes(_))
        )
    }

    /// Resolve the actual image before checking aliases, waiting or recording barriers.
    pub(crate) fn backing(&self, plane: u32) -> &Self {
        if plane == 1 {
            self.0.chroma.as_ref().unwrap_or(self)
        } else {
            self
        }
    }

    pub(crate) fn plane_view(&self, plane: u32) -> Option<vk::ImageView> {
        if plane == 1
            && let Some(chroma) = &self.0.chroma
        {
            return chroma.0.views.first().copied();
        }
        self.plane_views()
            .get(usize::try_from(plane).ok()?)
            .copied()
    }

    /// The plane views owned by this Vulkan image only; empty for RGB.
    pub(crate) fn plane_views(&self) -> &[vk::ImageView] {
        if self.is_planar() { &self.0.views } else { &[] }
    }

    /// The display card slot associated with this private render image.
    pub(crate) fn scanout_copy(&self) -> Option<&ForeignImage> {
        self.0.scanout_copy.as_ref()
    }

    /// True for the import that receives transfer writes.
    pub(crate) fn fillable(&self) -> bool {
        self.0.fillable
    }

    pub(crate) fn usage(&self) -> ForeignUsage {
        self.0.usage
    }

    /// True if the caller has waited for the pending writers of the buffer object (its
    /// implicit write fences) and its owner does not write it while it may be sampled, so
    /// that render passes do not wait for them ([`GpuDevice::import_awaited_dmabuf`](crate::GpuDevice::import_awaited_dmabuf)).
    pub fn writers_awaited(&self) -> bool {
        self.0.awaited
    }

    /// True if the import is a render target whose pending readers and writers (its
    /// implicit fences) the caller waits for before every submission that renders to it,
    /// and whose owner does not use it meanwhile, so that render passes do not wait for them
    /// ([`GpuDevice::import_awaited_target`](crate::GpuDevice::import_awaited_target)).
    pub fn users_awaited(&self) -> bool {
        self.0.awaited && self.0.usage == ForeignUsage::RenderTarget
    }

    pub(crate) fn vk_format(&self) -> vk::Format {
        self.0.vk_format
    }

    /// The state of this import's image.
    pub(crate) fn state(&self) -> &Rc<ResourceState> {
        &self.0.state
    }

    /// The state that every import of the BO shares; only its last use is meaningful.
    pub(crate) fn bo_state(&self) -> &Rc<ResourceState> {
        &self.0.bo_state
    }

    /// The dmabuf fd, for the implicit sync ioctls.
    pub(crate) fn dmabuf(&self) -> BorrowedFd<'_> {
        use std::os::fd::AsFd;
        self.0
            .dmabuf
            .as_ref()
            .expect("a live import keeps its fd")
            .as_fd()
    }

    /// True if both handles are the same import.
    pub(crate) fn same(&self, other: &ForeignImage) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// True if both imports are of the same buffer object.
    pub(crate) fn same_bo(&self, other: &ForeignImage) -> bool {
        self.0.bo == other.0.bo
    }

    /// True if `device` imported the dmabuf.
    pub(crate) fn belongs_to(&self, device: &DeviceShared) -> bool {
        std::ptr::eq(&*self.0.shared, device)
    }

    /// The generation of the device that imported the dmabuf.
    pub(crate) fn device_epoch(&self) -> crate::DeviceEpoch {
        self.0.shared.epoch
    }
}

impl Drop for ForeignImageInner {
    fn drop(&mut self) {
        self.shared.assert_owner_thread();
        if let (Some(dmabuf), Some(counted)) = (self.dmabuf.take(), self.counted.take()) {
            self.shared.defer(
                self.state.last_use(),
                Garbage::Foreign {
                    image: self.image,
                    views: std::mem::take(&mut self.views),
                    memory: self.memory,
                    dmabuf,
                    counted: std::iter::once(counted)
                        .chain(self.plane_views_counted.drain(..))
                        .collect(),
                },
            );
        }
    }
}

/// Imports `d` for `usage`, what its use waits for awaited by the caller if `awaited`: checks
/// that every plane is a dma-buf, the format table, the plane count, that the planes are of
/// one BO, the size
/// against the device's largest extent, the layout against the format, the modifier and the
/// BO, and the image's extent (a 4:2:0 image's odd side rounded up to even, [`layout`])
/// against the device's largest, then creates the
/// image, imports the memory and creates the views of the use. A failure destroys what the
/// import created.
pub(crate) fn import(
    shared: &Rc<DeviceShared>,
    d: &DmabufDesc<'_>,
    usage: ForeignUsage,
    awaited: bool,
) -> Result<ForeignImage, ImportError> {
    let unsupported = ImportError::UnsupportedModifier {
        format: d.format,
        modifier: d.modifier,
    };
    // First, before any Vulkan call, which takes the fds as valid dma-bufs (m1a-plan F29).
    d.check_fds()?;
    let info = supported(&shared.formats, d, usage)?;
    let shape = ImportShape::of(d.format, usage).ok_or(unsupported)?;
    check_plane_count(d, &info)?;
    match plane_bo(d) {
        Err(ImportError::PlaneLayout)
            if usage == ForeignUsage::Sampled
                && d.format == Fourcc::NV12
                && d.modifier == Modifier::LINEAR
                && d.planes.len() == 2
                && d.planes.iter().all(|p| p.offset == 0)
                && let Some(limits) = shared.split_nv12 =>
        {
            split_nv12::import(shared, d, awaited, info, limits)
        }
        result => import_shaped(shared, d, result?, usage, awaited, info, shape),
    }
}

/// A private renderable image per scanout slot preserves partial updates.
/// Copy into the display device's LINEAR allocation at the end of each write.
pub(crate) fn staged_scanout(
    shared: &Rc<DeviceShared>,
    d: &DmabufDesc<'_>,
) -> Result<ForeignImage, ImportError> {
    let unsupported = || ImportError::UnsupportedModifier {
        format: d.format,
        modifier: d.modifier,
    };
    if d.modifier != Modifier::LINEAR
        || d.format != Fourcc::XRGB8888 && d.format != Fourcc::ARGB8888
    {
        return Err(unsupported());
    }
    let dst = import_rgb_for_fill(shared, d)?;
    for m in shared.formats.render_modifiers(d.format) {
        if !m.modifier.is_nvidia_block_linear_uncompressed() {
            continue;
        }
        let export = match crate::device::export::export(
            shared,
            d.format,
            m.modifier,
            m.planes,
            (d.width, d.height),
        ) {
            Ok(b) => b,
            Err(crate::device::ExportError::Gpu(e)) => return Err(e.into()),
            Err(_) => continue,
        };
        let mut src = import(
            shared,
            &export.desc(&export.planes()),
            ForeignUsage::RenderTarget,
            false,
        )?;
        Rc::get_mut(&mut src.0)
            .expect("new private target")
            .scanout_copy = Some(dst);
        return Ok(src);
    }
    Err(unsupported())
}

/// Imports the YCbCr dmabuf `d`, which the device exported itself, to fill its color planes
/// (`Submission::fill_planes`) as a client's producer would write them: an import of the
/// sampled shape that can also be copied to ([`ImportShape::fill_of`]), whose shape the
/// device is asked about before it is created, as the format table asks about the client
/// imports (PR-13). It has the plane views of a sampled import.
pub(crate) fn import_for_fill(
    shared: &Rc<DeviceShared>,
    d: &DmabufDesc<'_>,
) -> Result<ForeignImage, ImportError> {
    let unsupported = || ImportError::UnsupportedModifier {
        format: d.format,
        modifier: d.modifier,
    };
    // First, before any Vulkan call, which takes the fds as valid dma-bufs (m1a-plan F29).
    d.check_fds()?;
    let info = supported(&shared.formats, d, ForeignUsage::Sampled)?;
    check_plane_count(d, &info)?;
    let bo = plane_bo(d)?;
    let shape = ImportShape::fill_of(d.format).ok_or_else(unsupported)?;
    import_extent(&shared.instance, shared.physical, &shape, d.modifier).ok_or_else(unsupported)?;
    import_shaped(shared, d, bo, ForeignUsage::Sampled, false, info, shape)
}

/// Imports a sample-only RGB dmabuf `d`, which the device exported itself, so that the
/// start-up format check can fill it via `Submission::fill_image`.
pub(crate) fn import_rgb_for_fill(
    shared: &Rc<DeviceShared>,
    d: &DmabufDesc<'_>,
) -> Result<ForeignImage, ImportError> {
    let unsupported = || ImportError::UnsupportedModifier {
        format: d.format,
        modifier: d.modifier,
    };
    d.check_fds()?;
    let info = supported(&shared.formats, d, ForeignUsage::Sampled)?;
    check_plane_count(d, &info)?;
    let bo = plane_bo(d)?;
    let shape = ImportShape::fill_rgb_of(d.format).ok_or_else(unsupported)?;
    import_extent(&shared.instance, shared.physical, &shape, d.modifier).ok_or_else(unsupported)?;
    import_shaped(shared, d, bo, ForeignUsage::Sampled, false, info, shape)
}

/// [`import`] of `d`, whose planes lie in `bo`, with the modifier `info` of the format table,
/// as `shape`.
fn import_shaped(
    shared: &Rc<DeviceShared>,
    d: &DmabufDesc<'_>,
    bo: PlaneBo,
    usage: ForeignUsage,
    awaited: bool,
    info: ModifierInfo,
    shape: ImportShape,
) -> Result<ForeignImage, ImportError> {
    if d.width == 0 || d.height == 0 {
        return Err(GpuError::from(ContractError::OutOfBounds {
            what: "dmabuf size",
        })
        .into());
    }
    // Before the image's extent is worked out: an odd side past the limit may have none.
    if d.width > info.max_extent.0 || d.height > info.max_extent.1 {
        return Err(ImportError::TooLarge);
    }
    let spans: Vec<PlaneSpan> = d
        .planes
        .iter()
        .map(|p| PlaneSpan {
            offset: p.offset,
            stride: p.stride,
        })
        .collect();
    let extent = layout::check_planes(d.format, d.modifier, (d.width, d.height), &spans, bo.size)?;
    if extent.0 > info.max_extent.0 || extent.1 > info.max_extent.1 {
        return Err(ImportError::TooLarge);
    }
    import_checked(
        shared,
        d,
        bo,
        usage,
        awaited,
        extent,
        shape,
        Some((info.max_extent.1, &spans)),
    )
}

/// All memory spans and device limits have been checked for this image.
fn import_checked(
    shared: &Rc<DeviceShared>,
    d: &DmabufDesc<'_>,
    bo: PlaneBo,
    usage: ForeignUsage,
    awaited: bool,
    mut extent: (u32, u32),
    shape: ImportShape,
    padding: Option<(u32, &[PlaneSpan])>,
) -> Result<ForeignImage, ImportError> {
    let category = usage.category();
    let dmabuf = d.planes[0]
        .fd
        .try_clone_to_owned()
        .map_err(ImportError::FdDup)?;

    let layouts: Vec<vk::SubresourceLayout> = d
        .planes
        .iter()
        .map(|p| vk::SubresourceLayout {
            offset: u64::from(p.offset),
            size: 0,
            row_pitch: u64::from(p.stride),
            array_pitch: 0,
            depth_pitch: 0,
        })
        .collect();
    let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(d.modifier.0)
        .plane_layouts(&layouts);
    let mut external = vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut view_formats =
        vk::ImageFormatListCreateInfo::default().view_formats(&shape.view_formats);
    let modifiers = [d.modifier.0];
    let mut list =
        vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(&modifiers);
    // On NVIDIA 620.85.02 explicit modifier layouts corrupt chroma on both
    // upload and sampling. Ask for exactly one modifier and verify the driver's
    // layout before binding the external allocation. Never reinterpret padding.
    let native = d.modifier.is_nvidia_block_linear_uncompressed()
        && matches!(d.format, Fourcc::NV12 | Fourcc::P010);
    let mut create_info = vk::ImageCreateInfo::default()
        .flags(shape.flags)
        .image_type(vk::ImageType::TYPE_2D)
        .format(shape.format)
        .extent(vk::Extent3D {
            width: extent.0,
            height: extent.1,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(shape.usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .push_next(&mut external);
    create_info = if native {
        create_info.push_next(&mut list)
    } else {
        create_info.push_next(&mut explicit)
    };
    if !shape.view_formats.is_empty() {
        create_info = create_info.push_next(&mut view_formats);
    }
    let device = &shared.device;
    // Search only even heights in the next 512 rows. Alignment padding
    // between Y and UV means offset / pitch need not be an integer.
    let mut low = extent.1 / 2;
    let (max_height, spans) = padding.unwrap_or((extent.1, &[]));
    let mut high = extent.1.saturating_add(512).min(max_height) / 2;
    let (image, mut partial) = loop {
        // SAFETY: the format, modifier, flags, usage, view formats, plane count and extent were
        // checked against the format table, which was queried with the same shape; the extent
        // of a 4:2:0 image is even and the layout fits it in the BO; the create info lives on
        // this frame.
        let image = unsafe { device.create_image(&create_info, None) }
            .map_err(|e| shared.allocation_error("vkCreateImage(dmabuf)", e, category))?;
        let partial = PartialImport {
            shared,
            image,
            memory: vk::DeviceMemory::null(),
            views: Vec::new(),
        };
        if native {
            if layouts.len() != 2 {
                return Err(ImportError::PlaneLayout);
            }
            let mut uv_offset = 0;
            for (layout, aspect_mask) in layouts.iter().zip([
                vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
                vk::ImageAspectFlags::MEMORY_PLANE_1_EXT,
            ]) {
                // SAFETY: the two memory planes of the selected DRM modifier.
                let actual = unsafe {
                    device.get_image_subresource_layout(
                        image,
                        vk::ImageSubresource {
                            aspect_mask,
                            mip_level: 0,
                            array_layer: 0,
                        },
                    )
                };
                if actual.row_pitch != layout.row_pitch {
                    return Err(ImportError::PlaneLayout);
                }
                if aspect_mask == vk::ImageAspectFlags::MEMORY_PLANE_0_EXT {
                    if actual.offset != layout.offset {
                        return Err(ImportError::PlaneLayout);
                    }
                } else {
                    uv_offset = actual.offset;
                }
            }
            if uv_offset != layouts[1].offset {
                if shape.usage.contains(vk::ImageUsageFlags::TRANSFER_DST) {
                    return Err(ImportError::PlaneLayout);
                }
                // For a fixed block layout a taller Y plane cannot put UV
                // earlier. Each rejected image is destroyed before the retry.
                if uv_offset < layouts[1].offset {
                    low = extent.1 / 2 + 1;
                } else {
                    high = extent.1 / 2 - 1;
                }
                let pitch = layouts[0].row_pitch;
                let span = layouts[1].offset.saturating_sub(layouts[0].offset);
                let limit = span.checked_div(pitch).ok_or(ImportError::PlaneLayout)? / 2;
                high = high.min(u32::try_from(limit).unwrap_or(u32::MAX));
                while low <= high {
                    let mid = low + (high - low) / 2;
                    if let Ok(candidate) = layout::check_planes(
                        d.format,
                        d.modifier,
                        (extent.0, mid * 2),
                        spans,
                        bo.size,
                    ) {
                        extent = candidate;
                        break;
                    }
                    high = mid - 1;
                }
                if low > high {
                    return Err(ImportError::PlaneLayout);
                }
                create_info.extent.height = extent.1;
                continue;
            }
        }
        break (image, partial);
    };
    let (memory, bytes) = import_memory(shared, image, &dmabuf, bo.size, category)?;
    partial.memory = memory;
    // SAFETY: the memory is a new dedicated import for this image and is bound once.
    unsafe { device.bind_image_memory(image, memory, 0) }
        .map_err(|e| shared.allocation_error("vkBindImageMemory(dmabuf)", e, category))?;
    #[cfg(feature = "testing")]
    if shared.injected_loss_at(crate::device::LossStage::ImportMemory) {
        return Err(GpuError::DeviceLost.into());
    }
    let mut plane_views_counted = Vec::new();
    match FormatTable::sample_path(d.format) {
        Some(SamplePath::Planes(_)) if shape.view_formats.is_empty() => {
            let view = create_view(
                device,
                image,
                shape.format,
                vk::ComponentMapping::default(),
                Levels::all(1),
            )
            .map_err(|e| shared.allocation_error("vkCreateImageView(split NV12)", e, category))?;
            partial.views.push(view);
            plane_views_counted.push(shared.census.track(census_keys::IMAGE_PLANE_VIEWS));
        }
        Some(SamplePath::Planes(_)) => {
            let planes = format::color_planes(d.format);
            for (i, plane) in planes.iter().enumerate() {
                let index = u32::try_from(i).expect("a format has a few planes");
                let view = create_plane_view(device, image, index, plane.view).map_err(|e| {
                    ImportError::ImportFailedAt {
                        plane: index,
                        source: shared.allocation_error(
                            "vkCreateImageView(dmabuf plane)",
                            e,
                            category,
                        ),
                    }
                })?;
                partial.views.push(view);
                plane_views_counted.push(shared.census.track(census_keys::IMAGE_PLANE_VIEWS));
                #[cfg(feature = "testing")]
                if shared.injected_loss_at(crate::device::LossStage::ImportPlaneView(index))
                    && i + 1 < planes.len()
                {
                    return Err(GpuError::DeviceLost.into());
                }
            }
        }
        _ => {
            // Render targets need the identity swizzle
            // (VUID-VkRenderingInfo-colorAttachmentCount-09479); sampled X formats read
            // alpha as one.
            let identity = vk::ComponentMapping::default();
            let components = if usage == ForeignUsage::Sampled && FormatTable::is_opaque(d.format) {
                opaque_alpha(identity)
            } else {
                identity
            };
            let view = create_view(device, image, shape.format, components, Levels::all(1))
                .map_err(|e| shared.allocation_error("vkCreateImageView(dmabuf)", e, category))?;
            partial.views.push(view);
        }
    }
    let views = partial.finish();
    Ok(ForeignImage(Rc::new(ForeignImageInner {
        chroma: None,
        shared: Rc::clone(shared),
        bo: bo.id,
        image,
        views,
        memory,
        dmabuf: Some(dmabuf),
        size: (d.width, d.height),
        extent,
        format: d.format,
        modifier: d.modifier,
        usage,
        awaited,
        vk_format: shape.format,
        state: Rc::default(),
        bo_state: shared.foreign_bo_state(bo.id),
        counted: Some(shared.census.track_bytes(category.census_key(), bytes)),
        plane_views_counted,
        scanout_copy: None,
        fillable: shape.usage.contains(vk::ImageUsageFlags::TRANSFER_DST),
    })))
}

/// A view of color plane `plane` of the multi-planar `image` in `format`, with the identity
/// swizzle (the shader reads Y from `.r` and Cb, Cr from `.rg`).
fn create_plane_view(
    device: &ash::Device,
    image: vk::Image,
    plane: u32,
    format: vk::Format,
) -> Result<vk::ImageView, vk::Result> {
    let aspect = match plane {
        0 => vk::ImageAspectFlags::PLANE_0,
        1 => vk::ImageAspectFlags::PLANE_1,
        _ => vk::ImageAspectFlags::PLANE_2,
    };
    // SAFETY: the image is a multi-planar image bound to memory, created `MUTABLE_FORMAT`
    // and `EXTENDED_USAGE` with `format` in its view formats; the create info lives on this
    // frame.
    unsafe {
        device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .subresource_range(vk::ImageSubresourceRange {
                    aspect_mask: aspect,
                    base_mip_level: 0,
                    level_count: 1,
                    base_array_layer: 0,
                    layer_count: 1,
                }),
            None,
        )
    }
}

/// The modifier of `d` from the format table of `usage`.
fn supported(
    table: &FormatTable,
    d: &DmabufDesc<'_>,
    usage: ForeignUsage,
) -> Result<ModifierInfo, ImportError> {
    let modifiers = match usage {
        ForeignUsage::RenderTarget => table.render_modifiers(d.format),
        ForeignUsage::Sampled => table.sample_modifiers(d.format),
    };
    modifiers
        .iter()
        .find(|m| m.modifier == d.modifier)
        .copied()
        .ok_or(ImportError::UnsupportedModifier {
            format: d.format,
            modifier: d.modifier,
        })
}

/// `d` has the planes its modifier has (`info`, the format table's): another count is the
/// client's error (`PlaneCount`), judged before the planes' BOs are (CXM4-4: planes in
/// separate BOs of a wrong count are the client's, not a buffer this device cannot use).
fn check_plane_count(d: &DmabufDesc<'_>, info: &ModifierInfo) -> Result<(), ImportError> {
    let got = u32::try_from(d.planes.len()).unwrap_or(u32::MAX);
    if got == info.planes {
        Ok(())
    } else {
        Err(ImportError::PlaneCount {
            expected: info.planes,
            got,
        })
    }
}

/// The BO of the planes of `d` and its size: every plane fd must be a dma-buf of one BO.
/// Separate fds of one BO (mpv's planes, m5b Y0b) are one BO; planes in two BOs are
/// `PlaneLayout` here. A supported split NV12 import checks each BO separately.
fn plane_bo(d: &DmabufDesc<'_>) -> Result<PlaneBo, ImportError> {
    let first = d.planes.first().ok_or(ImportError::PlaneLayout)?;
    let ids = d
        .planes
        .iter()
        .map(|p| dmabuf_id(p.fd))
        .collect::<Result<Vec<_>, _>>()?;
    let id = ids[0];
    if ids.iter().any(|&other| other != id) {
        return Err(ImportError::PlaneLayout);
    }
    // A dma-buf's size is its end (`dma_buf_llseek`); the file offset means nothing for a
    // dma-buf, so moving it is harmless.
    let size = rustix::fs::seek(first.fd, rustix::fs::SeekFrom::End(0))
        .map_err(|_| ImportError::NotDmabuf)?;
    Ok(PlaneBo { id, size })
}

/// The BO of a dma-buf fd: its (st_dev, st_ino), if the fd is a dma-buf.
fn dmabuf_id(fd: BorrowedFd<'_>) -> Result<BoId, ImportError> {
    if !is_dmabuf(fd) {
        return Err(ImportError::NotDmabuf);
    }
    let stat = rustix::fs::fstat(fd).map_err(|_| ImportError::NotDmabuf)?;
    Ok(BoId {
        dev: stat.st_dev,
        ino: stat.st_ino,
    })
}

/// True if `fd` is a dma-buf: its file system is dma-buf's.
pub(crate) fn is_dmabuf(fd: BorrowedFd<'_>) -> bool {
    rustix::fs::fstatfs(fd).is_ok_and(|fs| u64::try_from(fs.f_type).ok() == Some(DMA_BUF_MAGIC))
}

/// A dedicated import of a dup of `dmabuf`, a BO of `bo_size` bytes, for `image`. The
/// allocation size is the image's requirement, which the BO must hold. The memory type is
/// common to the image and the dmabuf. Returns the memory and its size.
fn import_memory(
    shared: &DeviceShared,
    image: vk::Image,
    dmabuf: &OwnedFd,
    bo_size: u64,
    category: MemoryCategory,
) -> Result<(vk::DeviceMemory, u64), ImportError> {
    let device = &shared.device;
    // SAFETY: the image was created on this device.
    let requirements = unsafe { device.get_image_memory_requirements(image) };
    if requirements.size > bo_size {
        return Err(ImportError::BufferTooSmall {
            size: bo_size,
            needed: requirements.size,
        });
    }
    let mut fd_properties = vk::MemoryFdPropertiesKHR::default();
    #[cfg(feature = "testing")]
    let injected = shared.injection.fd_properties_failure();
    #[cfg(not(feature = "testing"))]
    let injected = None;
    match injected {
        Some(e) => Err(e),
        // SAFETY: a query on a live device with a valid dmabuf fd.
        None => unsafe {
            shared.memory_fd.get_memory_fd_properties(
                vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
                dmabuf.as_raw_fd(),
                &mut fd_properties,
            )
        },
    }
    .map_err(|e| shared.allocation_error("vkGetMemoryFdPropertiesKHR", e, category))?;
    let types = requirements.memory_type_bits & fd_properties.memory_type_bits;
    if types == 0 {
        return Err(GpuError::Vulkan {
            op: "choosing a memory type for a dmabuf import",
            code: vk::Result::ERROR_INVALID_EXTERNAL_HANDLE.as_raw(),
        }
        .into());
    }
    let dup = dmabuf.try_clone().map_err(ImportError::FdDup)?;
    let mut import = vk::ImportMemoryFdInfoKHR::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
        .fd(dup.as_raw_fd());
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
    let info = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(types.trailing_zeros())
        .push_next(&mut import)
        .push_next(&mut dedicated);
    // SAFETY: the allocate info lives on this frame; the memory type is one that both the
    // image and the dmabuf accept.
    let memory = unsafe { device.allocate_memory(&info, None) }
        .map_err(|e| shared.allocation_error("vkAllocateMemory(dmabuf import)", e, category))?;
    // On success the import owns the fd.
    let _owned_by_vulkan = dup.into_raw_fd();
    Ok((memory, requirements.size))
}

/// An import being created: destroyed if creation fails before it becomes a
/// [`ForeignImage`].
struct PartialImport<'s> {
    shared: &'s DeviceShared,
    image: vk::Image,
    memory: vk::DeviceMemory,
    views: Vec<vk::ImageView>,
}

impl PartialImport<'_> {
    /// Hands the objects over to a [`ForeignImage`]: returns the views.
    fn finish(mut self) -> Vec<vk::ImageView> {
        self.image = vk::Image::null();
        self.memory = vk::DeviceMemory::null();
        std::mem::take(&mut self.views)
    }
}

impl Drop for PartialImport<'_> {
    fn drop(&mut self) {
        let device = &self.shared.device;
        for view in self.views.drain(..) {
            // SAFETY: the view was never used.
            unsafe { device.destroy_image_view(view, None) };
        }
        // SAFETY: the objects were never used; null handles (after `finish`) are ignored.
        unsafe { device.destroy_image(self.image, None) };
        // SAFETY: as above.
        unsafe { device.free_memory(self.memory, None) };
    }
}

/// The format table of a physical device: for every DRM format koke-gpu imports, the
/// modifiers with the features of each use whose import query succeeds with the same shape
/// as [`import`] and reports the dmabuf as importable. An RGB format's modifier needs the
/// use's features; a YCbCr format's needs `SAMPLED_IMAGE` and a linear filter on every plane
/// view's format with the same modifier (the views are what the shader samples).
pub(crate) fn probe_formats(instance: &ash::Instance, physical: vk::PhysicalDevice) -> FormatTable {
    let mut table = FormatTable::default();
    for fourcc in format::fourccs() {
        let Some(vk_format) = format::vk_format(fourcc) else {
            continue;
        };
        let planar = matches!(
            FormatTable::sample_path(fourcc),
            Some(SamplePath::Planes(_))
        );
        let plane_views: Vec<Vec<vk::DrmFormatModifierPropertiesEXT>> = if planar {
            format::color_planes(fourcc)
                .iter()
                .map(|p| modifier_properties(instance, physical, p.view))
                .collect()
        } else {
            Vec::new()
        };
        for m in modifier_properties(instance, physical, vk_format) {
            for usage in [ForeignUsage::RenderTarget, ForeignUsage::Sampled] {
                let Some(shape) = ImportShape::of(fourcc, usage) else {
                    continue;
                };
                let featured = if planar {
                    plane_views.iter().all(|views| {
                        views.iter().any(|v| {
                            v.drm_format_modifier == m.drm_format_modifier
                                && v.drm_format_modifier_tiling_features.contains(
                                    vk::FormatFeatureFlags::SAMPLED_IMAGE
                                        | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR,
                                )
                        })
                    })
                } else {
                    m.drm_format_modifier_tiling_features
                        .contains(usage.features())
                };
                if !featured {
                    continue;
                }
                let modifier = Modifier(m.drm_format_modifier);
                let Some(max_extent) = import_extent(instance, physical, &shape, modifier) else {
                    continue;
                };
                let info = ModifierInfo {
                    modifier,
                    planes: m.drm_format_modifier_plane_count,
                    max_extent,
                };
                match usage {
                    ForeignUsage::RenderTarget => table.add_render(fourcc, info),
                    ForeignUsage::Sampled => table.add_sample(fourcc, info),
                }
            }
        }
    }
    table
}

fn modifier_properties(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: vk::Format,
) -> Vec<vk::DrmFormatModifierPropertiesEXT> {
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
    let mut properties = vk::FormatProperties2::default().push_next(&mut list);
    // SAFETY: a query on a live instance; the chain lives on this frame.
    unsafe { instance.get_physical_device_format_properties2(physical, format, &mut properties) };
    let count = list.drm_format_modifier_count as usize;
    let mut modifiers = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
        .drm_format_modifier_properties(&mut modifiers);
    let mut properties = vk::FormatProperties2::default().push_next(&mut list);
    // SAFETY: as above; the array has room for the count the first query returned.
    unsafe { instance.get_physical_device_format_properties2(physical, format, &mut properties) };
    let written = list.drm_format_modifier_count as usize;
    modifiers.truncate(written);
    modifiers
}

/// The largest extent of a dmabuf import of `shape` with `modifier`, or `None` if such an
/// import is not supported or not importable.
fn import_extent(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    shape: &ImportShape,
    modifier: Modifier,
) -> Option<(u32, u32)> {
    let mut modifier_info = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
        .drm_format_modifier(modifier.0)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let mut external_info = vk::PhysicalDeviceExternalImageFormatInfo::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut view_formats =
        vk::ImageFormatListCreateInfo::default().view_formats(&shape.view_formats);
    let mut info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(shape.format)
        .ty(vk::ImageType::TYPE_2D)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(shape.usage)
        .flags(shape.flags)
        .push_next(&mut external_info)
        .push_next(&mut modifier_info);
    if !shape.view_formats.is_empty() {
        info = info.push_next(&mut view_formats);
    }
    let mut external = vk::ExternalImageFormatProperties::default();
    let mut properties = vk::ImageFormatProperties2::default().push_next(&mut external);
    // SAFETY: a query on a live instance; the chains live on this frame.
    let result = unsafe {
        instance.get_physical_device_image_format_properties2(physical, &info, &mut properties)
    };
    let extent = properties.image_format_properties.max_extent;
    let importable = external
        .external_memory_properties
        .external_memory_features
        .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE);
    (result.is_ok() && importable).then_some((extent.width, extent.height))
}

#[cfg(test)]
mod tests {
    use std::os::fd::{AsFd, OwnedFd};

    use super::{DmabufDesc, DmabufPlane, ForeignUsage, ImportShape, plane_bo};
    use crate::error::ImportError;
    use crate::format::{Fourcc, Modifier};
    use ash::vk;

    fn desc<'a>(planes: &'a [DmabufPlane<'a>]) -> DmabufDesc<'a> {
        DmabufDesc {
            width: 16,
            height: 16,
            format: Fourcc::ARGB8888,
            modifier: Modifier::LINEAR,
            planes,
        }
    }

    #[test]
    fn plane_fds_that_are_not_dmabufs_are_rejected() {
        let memfd =
            rustix::fs::memfd_create("koke-gpu-not-a-dmabuf", rustix::fs::MemfdFlags::CLOEXEC)
                .expect("memfd_create");
        rustix::fs::ftruncate(&memfd, 1 << 20).expect("ftruncate");
        let (pipe, _writer) = std::io::pipe().expect("a pipe");
        let pipe = OwnedFd::from(pipe);
        for fd in [memfd.as_fd(), pipe.as_fd()] {
            let planes = [DmabufPlane {
                fd,
                offset: 0,
                stride: 64,
            }];
            assert!(matches!(
                plane_bo(&desc(&planes)),
                Err(ImportError::NotDmabuf)
            ));
        }
    }

    #[test]
    fn a_dmabuf_without_planes_is_rejected() {
        assert!(matches!(
            plane_bo(&desc(&[])),
            Err(ImportError::PlaneLayout)
        ));
    }

    #[test]
    fn imports_can_be_copied_to_the_host() {
        for usage in [ForeignUsage::RenderTarget, ForeignUsage::Sampled] {
            assert!(usage.vk().contains(vk::ImageUsageFlags::TRANSFER_SRC));
            assert!(
                usage
                    .features()
                    .contains(vk::FormatFeatureFlags::TRANSFER_SRC)
            );
        }
    }

    /// The probe and the import create YCbCr images alike: `MUTABLE_FORMAT` and
    /// `EXTENDED_USAGE` with the multi-planar format and its plane views listed, sampled only
    /// (PR-13, m5b-tables 4.7.4).
    #[test]
    fn yuv_imports_are_mutable_images_listing_their_plane_views() {
        let flags = vk::ImageCreateFlags::MUTABLE_FORMAT | vk::ImageCreateFlags::EXTENDED_USAGE;
        for (fourcc, format, views) in [
            (
                Fourcc::NV12,
                vk::Format::G8_B8R8_2PLANE_420_UNORM,
                [vk::Format::R8_UNORM, vk::Format::R8G8_UNORM],
            ),
            (
                Fourcc::P010,
                vk::Format::G10X6_B10X6R10X6_2PLANE_420_UNORM_3PACK16,
                [vk::Format::R16_UNORM, vk::Format::R16G16_UNORM],
            ),
        ] {
            let shape = ImportShape::of(fourcc, ForeignUsage::Sampled).expect("sampled");
            assert_eq!(shape.format, format);
            assert_eq!(shape.flags, flags);
            assert_eq!(shape.usage, vk::ImageUsageFlags::SAMPLED);
            assert_eq!(shape.view_formats, [format, views[0], views[1]]);
            assert_eq!(ImportShape::of(fourcc, ForeignUsage::RenderTarget), None);
        }
    }

    #[test]
    fn rgb_imports_are_viewed_in_their_format() {
        for usage in [ForeignUsage::RenderTarget, ForeignUsage::Sampled] {
            let shape = ImportShape::of(Fourcc::ARGB2101010, usage).expect("RGB10 imports");
            assert_eq!(shape.format, vk::Format::A2R10G10B10_UNORM_PACK32);
            assert_eq!(shape.flags, vk::ImageCreateFlags::empty());
            assert_eq!(shape.usage, usage.vk());
            assert!(shape.view_formats.is_empty());
        }
        assert_eq!(ImportShape::of(Fourcc(0), ForeignUsage::Sampled), None);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Device-owned images allocated with gpu-allocator.

use std::cell::RefCell;
use std::rc::Rc;

use ash::vk;

use crate::barrier::Levels;
use crate::device::{DeviceShared, Garbage};
use crate::error::{ContractError, GpuError};
use crate::memory::{Block, MemoryCategory};
use crate::mip;
use crate::pipeline::vk_image_format;
use crate::submit_plan::ResourceState;

pub(crate) mod host_copy;

/// The format of a device-owned image. Ordered only so that it can key maps (a pool's).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImageFormat {
    /// `R16G16B16A16_SFLOAT`, the scene format.
    Rgba16Float,
    /// `B8G8R8A8_UNORM`.
    Bgra8Unorm,
    /// `R8G8B8A8_UNORM`.
    Rgba8Unorm,
    /// `A2R10G10B10_UNORM_PACK32`, the layout of `ARGB2101010` and `XRGB2101010`.
    A2r10g10b10Unorm,
    /// `A2B10G10R10_UNORM_PACK32`, the layout of `ABGR2101010` and `XBGR2101010`.
    A2b10g10r10Unorm,
    /// `R16G16B16A16_UNORM`: a table of code values. Sampled only: nothing draws into it.
    Rgba16Unorm,
    /// `R8_UNORM`: a coverage. Draws sample each pixel as white premultiplied by it (every
    /// channel reads its one byte).
    R8Unorm,
}

impl ImageFormat {
    /// Every format.
    pub(crate) const ALL: [ImageFormat; 7] = [
        ImageFormat::Rgba16Float,
        ImageFormat::Bgra8Unorm,
        ImageFormat::Rgba8Unorm,
        ImageFormat::A2r10g10b10Unorm,
        ImageFormat::A2b10g10r10Unorm,
        ImageFormat::Rgba16Unorm,
        ImageFormat::R8Unorm,
    ];

    /// The bytes of one pixel.
    pub(crate) fn pixel_bytes(self) -> u32 {
        match self {
            ImageFormat::Rgba16Float | ImageFormat::Rgba16Unorm => 8,
            ImageFormat::Bgra8Unorm
            | ImageFormat::Rgba8Unorm
            | ImageFormat::A2r10g10b10Unorm
            | ImageFormat::A2b10g10r10Unorm => 4,
            ImageFormat::R8Unorm => 1,
        }
    }

    /// What the channels of a sampled view read; alpha one if `opaque`.
    fn sampled_components(self, opaque: bool) -> vk::ComponentMapping {
        let color = match self {
            ImageFormat::R8Unorm => vk::ComponentMapping {
                r: vk::ComponentSwizzle::R,
                g: vk::ComponentSwizzle::R,
                b: vk::ComponentSwizzle::R,
                a: vk::ComponentSwizzle::R,
            },
            _ => vk::ComponentMapping::default(),
        };
        if opaque { opaque_alpha(color) } else { color }
    }
}

/// `components` with alpha read as one.
pub(crate) fn opaque_alpha(components: vk::ComponentMapping) -> vk::ComponentMapping {
    components.a(vk::ComponentSwizzle::ONE)
}

/// What an image may be used for. Ordered only so that it can key maps (a pool's).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImageUsage {
    /// Sampled by draws.
    pub sampled: bool,
    /// Rendered to.
    pub render_target: bool,
    /// The destination of uploads.
    pub upload_dst: bool,
    /// The source of copies to the host.
    pub copy_src: bool,
}

impl ImageUsage {
    fn vk(self) -> vk::ImageUsageFlags {
        let mut flags = vk::ImageUsageFlags::empty();
        for (on, flag) in [
            (self.sampled, vk::ImageUsageFlags::SAMPLED),
            (self.render_target, vk::ImageUsageFlags::COLOR_ATTACHMENT),
            (self.upload_dst, vk::ImageUsageFlags::TRANSFER_DST),
            (self.copy_src, vk::ImageUsageFlags::TRANSFER_SRC),
        ] {
            if on {
                flags |= flag;
            }
        }
        flags
    }
}

/// How to create an [`Image`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ImageDesc {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// The format.
    pub format: ImageFormat,
    /// The allowed usage.
    pub usage: ImageUsage,
    /// Makes the sampled view read alpha as one.
    pub opaque: bool,
    /// The census category of the memory.
    pub category: MemoryCategory,
    /// The levels of the mip chain: 1, or up to `⌊log2(max(width, height))⌋ + 1` for an image
    /// that [`Submission::generate_mips`](crate::Submission::generate_mips) fills from level 0.
    /// A chain of more levels needs `sampled`, `copy_src` and `upload_dst` usage (its blits)
    /// and a format the device can blit with a linear filter
    /// ([`ContractError::MipsUnsupported`]). Render passes draw to level 0; the sampled
    /// view covers every level.
    pub mip_levels: u32,
}

/// A device-owned image. Cheap to clone; not `Send`.
#[derive(Clone, Debug)]
pub struct Image(Rc<ImageInner>);

#[derive(Debug)]
struct ImageInner {
    shared: Rc<DeviceShared>,
    image: vk::Image,
    /// Identity view for rendering; null without `render_target`.
    attachment_view: vk::ImageView,
    /// View for sampling ([`ImageFormat::sampled_components`]); null without `sampled`.
    sampled_view: vk::ImageView,
    desc: ImageDesc,
    /// A `RefCell` only for [`Image::count_as`], which moves its census entry.
    block: RefCell<Option<Block>>,
    state: Rc<ResourceState>,
}

impl Image {
    /// The size in pixels (width, height).
    pub fn size(&self) -> (u32, u32) {
        (self.0.desc.width, self.0.desc.height)
    }

    /// The format.
    pub fn format(&self) -> ImageFormat {
        self.0.desc.format
    }

    /// The levels of the mip chain.
    pub fn mip_levels(&self) -> u32 {
        self.0.desc.mip_levels
    }

    /// Counts the image's memory under `category` from now on instead of the one it was
    /// created with: the image is lent out, idle or given back by a pool, and the census
    /// counts it by its current holder (ADR-005 addendum M4, 2). Touches no Vulkan object.
    pub fn count_as(&self, category: MemoryCategory) {
        if let Some(block) = self.0.block.borrow_mut().as_mut() {
            block.count_as(category);
        }
    }

    /// Every level of the image, for barriers.
    pub(crate) fn levels(&self) -> Levels {
        Levels::all(self.0.desc.mip_levels)
    }

    pub(crate) fn handle(&self) -> vk::Image {
        self.0.image
    }

    pub(crate) fn usage(&self) -> ImageUsage {
        self.0.desc.usage
    }

    pub(crate) fn attachment_view(&self) -> vk::ImageView {
        self.0.attachment_view
    }

    pub(crate) fn sampled_view(&self) -> vk::ImageView {
        self.0.sampled_view
    }

    pub(crate) fn state(&self) -> &Rc<ResourceState> {
        &self.0.state
    }

    /// True if both handles are the same image.
    pub(crate) fn same(&self, other: &Image) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    /// True if `device` created the image.
    pub(crate) fn belongs_to(&self, device: &DeviceShared) -> bool {
        std::ptr::eq(&*self.0.shared, device)
    }

    /// The generation of the device that created the image.
    pub(crate) fn device_epoch(&self) -> crate::DeviceEpoch {
        self.0.shared.epoch
    }

    /// The point of the last successful submission that used the image
    /// ([`GpuPoint::ZERO`](koke_resource::retire::GpuPoint::ZERO) if none did): once the
    /// device has completed it, no submission so far reads or writes the image.
    pub fn last_use(&self) -> koke_resource::retire::GpuPoint {
        self.0.state.last_use()
    }
}

impl Drop for ImageInner {
    fn drop(&mut self) {
        self.shared.assert_owner_thread();
        if let Some(block) = self.block.get_mut().take() {
            let views = [self.attachment_view, self.sampled_view]
                .into_iter()
                .filter(|v| *v != vk::ImageView::null())
                .collect();
            self.shared.defer(
                self.state.last_use(),
                Garbage::Image {
                    image: self.image,
                    views,
                    block,
                },
            );
        }
    }
}

/// The memory an image of `d` takes, without creating it: the `VkMemoryRequirements.size`
/// that [`create`] allocates and the census counts.
pub(crate) fn bytes(shared: &DeviceShared, d: &ImageDesc) -> Result<u64, GpuError> {
    let info = checked_info(shared, d, vk::ImageUsageFlags::empty())?;
    let mut requirements = vk::MemoryRequirements2::default();
    // SAFETY: a query on the live device (Vulkan 1.3 core) with a create info checked like
    // vkCreateImage's; both structures live on this frame.
    unsafe {
        shared.device.get_device_image_memory_requirements(
            &vk::DeviceImageMemoryRequirements::default().create_info(&info),
            &mut requirements,
        );
    }
    Ok(requirements.memory_requirements.size)
}

/// The create info of an optimally tiled image of `d` with the usage `besides` its own, after
/// the checks that make it valid
/// for this device: a size within the format's limits, levels its format can blit and
/// filter, and a usage.
fn checked_info(
    shared: &DeviceShared,
    d: &ImageDesc,
    besides: vk::ImageUsageFlags,
) -> Result<vk::ImageCreateInfo<'static>, GpuError> {
    if d.width == 0 || d.height == 0 {
        return Err(ContractError::OutOfBounds { what: "image size" }.into());
    }
    mip::check_levels((d.width, d.height), d.mip_levels, d.usage)?;
    let usage = d.usage.vk();
    if usage.is_empty() {
        return Err(ContractError::MissingUsage {
            needed: "at least one image usage",
        }
        .into());
    }
    let usage = usage | besides;
    let format = vk_image_format(d.format);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(vk::Extent3D {
            width: d.width,
            height: d.height,
            depth: 1,
        })
        .mip_levels(d.mip_levels)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(usage)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    // SAFETY: a query on the live instance. An extent beyond the limits it reports would be
    // invalid usage of vkCreateImage, so it is checked first.
    let limits = unsafe {
        shared.instance.get_physical_device_image_format_properties(
            shared.physical,
            format,
            vk::ImageType::TYPE_2D,
            vk::ImageTiling::OPTIMAL,
            usage,
            vk::ImageCreateFlags::empty(),
        )
    }
    .map_err(|e| shared.error("vkGetPhysicalDeviceImageFormatProperties", e))?;
    if d.width > limits.max_extent.width || d.height > limits.max_extent.height {
        return Err(ContractError::OutOfBounds { what: "image size" }.into());
    }
    if d.mip_levels > limits.max_mip_levels {
        return Err(ContractError::OutOfBounds { what: "mip levels" }.into());
    }
    if d.mip_levels > 1 {
        // SAFETY: a query on the live instance.
        let properties = unsafe {
            shared
                .instance
                .get_physical_device_format_properties(shared.physical, format)
        };
        mip::check_features(properties.optimal_tiling_features)?;
    }
    Ok(info)
}

/// Creates an optimally tiled image, usable for `besides` too, with the views its usage
/// needs. Its memory is dedicated when the driver requires or prefers it.
pub(crate) fn create(
    shared: &Rc<DeviceShared>,
    d: &ImageDesc,
    besides: vk::ImageUsageFlags,
) -> Result<Image, GpuError> {
    let info = checked_info(shared, d, besides)?;
    let format = info.format;
    let device = &shared.device;
    // SAFETY: the format, usage and extent are supported (`checked_info` queried them); the
    // create info lives on this frame.
    let image = unsafe { device.create_image(&info, None) }
        .map_err(|e| shared.allocation_error("vkCreateImage", e, d.category))?;
    let mut partial = PartialImage {
        shared,
        image,
        views: Vec::new(),
        block: None,
    };
    let mut dedicated = vk::MemoryDedicatedRequirements::default();
    let mut requirements = vk::MemoryRequirements2::default().push_next(&mut dedicated);
    // SAFETY: the image was created on this device; the chain lives on this frame.
    unsafe {
        device.get_image_memory_requirements2(
            &vk::ImageMemoryRequirementsInfo2::default().image(image),
            &mut requirements,
        );
    }
    let requirements = requirements.memory_requirements;
    let dedicated =
        dedicated.requires_dedicated_allocation != 0 || dedicated.prefers_dedicated_allocation != 0;
    let block = partial.block.insert(Block::allocate(
        shared,
        requirements,
        image,
        dedicated,
        d.category,
    )?);
    // SAFETY: the memory is new, meets the image's requirements and is bound once.
    unsafe { device.bind_image_memory(image, block.memory(), block.offset()) }
        .map_err(|e| shared.allocation_error("vkBindImageMemory", e, d.category))?;
    // Render passes draw to level 0; sampling reads every level.
    let attachment_view = if d.usage.render_target {
        partial.view(format, vk::ComponentMapping::default(), Levels::all(1))?
    } else {
        vk::ImageView::null()
    };
    let sampled_view = if d.usage.sampled {
        let components = d.format.sampled_components(d.opaque);
        partial.view(format, components, Levels::all(d.mip_levels))?
    } else {
        vk::ImageView::null()
    };
    let block = partial.finish();
    Ok(Image(Rc::new(ImageInner {
        shared: Rc::clone(shared),
        image,
        attachment_view,
        sampled_view,
        desc: *d,
        block: RefCell::new(block),
        state: Rc::default(),
    })))
}

/// An image being created: destroyed with its views and memory if creation fails before it
/// becomes an [`Image`].
struct PartialImage<'s> {
    shared: &'s DeviceShared,
    image: vk::Image,
    views: Vec<vk::ImageView>,
    block: Option<Block>,
}

impl PartialImage<'_> {
    /// A 2D color view of `levels` whose channels read `components`.
    fn view(
        &mut self,
        format: vk::Format,
        components: vk::ComponentMapping,
        levels: Levels,
    ) -> Result<vk::ImageView, GpuError> {
        let view = create_view(&self.shared.device, self.image, format, components, levels)
            .map_err(|e| self.shared.error("vkCreateImageView", e))?;
        self.views.push(view);
        Ok(view)
    }

    /// Hands the image, views and memory over to an [`Image`]; returns the memory.
    fn finish(mut self) -> Option<Block> {
        self.image = vk::Image::null();
        self.views.clear();
        self.block.take()
    }
}

impl Drop for PartialImage<'_> {
    fn drop(&mut self) {
        for &view in &self.views {
            // SAFETY: the view was never used.
            unsafe { self.shared.device.destroy_image_view(view, None) };
        }
        // SAFETY: the image was never used (a null handle after `finish` is ignored).
        unsafe { self.shared.device.destroy_image(self.image, None) };
        if let Some(block) = self.block.take() {
            block.free(self.shared);
        }
    }
}

/// A 2D color view of `levels` of an image whose channels read `components`.
pub(crate) fn create_view(
    device: &ash::Device,
    image: vk::Image,
    format: vk::Format,
    components: vk::ComponentMapping,
    levels: Levels,
) -> Result<vk::ImageView, vk::Result> {
    // SAFETY: the image is bound to memory; the create info lives on this frame.
    unsafe {
        device.create_image_view(
            &vk::ImageViewCreateInfo::default()
                .image(image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(format)
                .components(components)
                .subresource_range(levels.vk()),
            None,
        )
    }
}

#[cfg(test)]
mod tests {
    use ash::vk::ComponentSwizzle as Swizzle;

    use super::ImageFormat;

    /// A coverage is sampled as white premultiplied by it; every other format as it is.
    #[test]
    fn a_coverage_reads_its_byte_in_every_channel() {
        for format in ImageFormat::ALL {
            let read = if format == ImageFormat::R8Unorm {
                [Swizzle::R; 4]
            } else {
                [Swizzle::IDENTITY; 4]
            };
            let c = format.sampled_components(false);
            assert_eq!([c.r, c.g, c.b, c.a], read, "{format:?}");
            let c = format.sampled_components(true);
            assert_eq!([c.r, c.g, c.b], read[..3], "{format:?}, opaque");
            assert_eq!(c.a, Swizzle::ONE, "{format:?}, opaque");
        }
    }
}

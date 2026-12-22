// SPDX-License-Identifier: GPL-3.0-or-later
//! Dmabufs the device allocates itself: a `DRM_FORMAT_MODIFIER` image of exactly one
//! modifier whose memory is exported as a dma-buf, described by the memory plane layout the
//! driver chose. The client-format check imports them as a client's buffers are imported;
//! YCbCr ones, which GBM cannot allocate (m5b Y0a, J-2493), can be filled with known codes
//! ([`export_filled`]) for the YCbCr part of the check (koke-render's) and for tests.
//!
//! The exporting image and its memory are destroyed once the fd is taken: the fd holds the
//! buffer object, and every later use is through an import of it, the fill's too.

use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};

use ash::vk;

use super::{DeviceShared, GpuDevice};
use crate::dmabuf::{self, DmabufDesc, DmabufPlane, ForeignUsage, ImportShape};
use crate::error::{GpuError, ImportError, SubmitError};
use crate::format::{self, FormatTable, Fourcc, Modifier, SamplePath};
use crate::memory::MemoryCategory;

/// A dma-buf the device allocated, and its layout.
#[derive(Debug)]
pub struct ExportedDmabuf {
    fd: OwnedFd,
    extent: (u32, u32),
    format: Fourcc,
    modifier: Modifier,
    /// (offset, row pitch) of each memory plane.
    planes: Vec<(u32, u32)>,
    size: u64,
}

impl ExportedDmabuf {
    /// The planes, each borrowing the one fd.
    pub fn planes(&self) -> Vec<DmabufPlane<'_>> {
        self.planes
            .iter()
            .map(|&(offset, stride)| DmabufPlane {
                fd: self.fd.as_fd(),
                offset,
                stride,
            })
            .collect()
    }

    /// The import description of the buffer with `planes` (from [`ExportedDmabuf::planes`]).
    pub fn desc<'a>(&self, planes: &'a [DmabufPlane<'a>]) -> DmabufDesc<'a> {
        DmabufDesc {
            width: self.extent.0,
            height: self.extent.1,
            format: self.format,
            modifier: self.modifier,
            planes,
        }
    }

    /// The dma-buf fd.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    /// The size of the buffer object in bytes.
    pub fn size(&self) -> u64 {
        self.size
    }
}

/// Why a dmabuf could not be exported (or filled).
#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    /// The device does not export images of this format, modifier and extent (or does not
    /// sample the format with the modifier, for a filled one).
    #[error("the device does not export this format and modifier")]
    Unsupported,
    /// A Vulkan call failed.
    #[error(transparent)]
    Gpu(#[from] GpuError),
    /// The import that fills the dmabuf failed.
    #[error("importing the dmabuf to fill it: {0}")]
    Import(#[source] ImportError),
    /// The submission of the fill failed.
    #[error("submitting the fill of the dmabuf: {0}")]
    Submit(#[source] SubmitError),
}

/// How an exported image of `format` is created: with the union of the usages of its
/// imports (RGB: render target and sampled, or sampled and transfer-dst when the modifier
/// is sample-only; YCbCr: sampled and the fill's copy), so that the driver lays it out for
/// them.
fn export_shape(format: Fourcc, render_target: bool) -> Option<ImportShape> {
    match FormatTable::sample_path(format)? {
        SamplePath::Rgb if render_target => {
            let mut shape = ImportShape::of(format, ForeignUsage::Sampled)?;
            shape.usage |= ImportShape::of(format, ForeignUsage::RenderTarget)?.usage;
            Some(shape)
        }
        SamplePath::Rgb => ImportShape::fill_rgb_of(format),
        SamplePath::Planes(_) => ImportShape::fill_of(format),
    }
}

/// A dmabuf of the YCbCr `format` with exactly `modifier` and the memory planes the format
/// table gives it, of `extent`, exported by the device and filled with `planes` (see
/// [`GpuDevice::export_filled_ycbcr`]): the fill is an import of it that copies each color
/// plane, submitted before this returns; the import is gone once the submission completes.
pub(crate) fn export_filled(
    device: &GpuDevice,
    format: Fourcc,
    modifier: Modifier,
    extent: (u32, u32),
    planes: &[&[u8]],
) -> Result<ExportedDmabuf, ExportError> {
    let shared = &device.0;
    if !matches!(
        FormatTable::sample_path(format),
        Some(SamplePath::Planes(_))
    ) {
        return Err(ExportError::Unsupported);
    }
    let info = shared
        .formats
        .sample_modifiers(format)
        .iter()
        .find(|m| m.modifier == modifier)
        .copied()
        .ok_or(ExportError::Unsupported)?;
    let exported = export(shared, format, modifier, info.planes, extent)?;
    let memory_planes = exported.planes();
    let writer = dmabuf::import_for_fill(shared, &exported.desc(&memory_planes))
        .map_err(ExportError::Import)?;
    let mut s = device.begin_submission()?;
    s.fill_planes(&writer, planes)?;
    s.submit().map_err(ExportError::Submit)?;
    drop(writer);
    Ok(exported)
}

const CATEGORY: MemoryCategory = MemoryCategory::ImportedDmabuf;

/// Allocates a dmabuf of `format` with exactly `modifier` and `planes` memory planes, of
/// `extent` (width, height). `Unsupported` for a zero side or an image the device cannot
/// export.
pub(crate) fn export(
    shared: &DeviceShared,
    format: Fourcc,
    modifier: Modifier,
    planes: u32,
    extent: (u32, u32),
) -> Result<ExportedDmabuf, ExportError> {
    let render_target = shared
        .formats
        .render_modifiers(format)
        .iter()
        .any(|m| m.modifier == modifier);
    let shape = export_shape(format, render_target).ok_or(ExportError::Unsupported)?;
    // VUID-VkImageCreateInfo-extent-00944, -00945.
    if extent.0 == 0 || extent.1 == 0 {
        return Err(ExportError::Unsupported);
    }
    // A 4:2:0 image has even sides (VUID-VkImageCreateInfo-format-04712, -04713).
    let subsampled = format::color_planes(format).iter().any(|p| p.subsampled);
    if subsampled && !(extent.0.is_multiple_of(2) && extent.1.is_multiple_of(2)) {
        return Err(ExportError::Unsupported);
    }
    if !exportable(shared, &shape, modifier, extent)? {
        return Err(ExportError::Unsupported);
    }
    let modifiers = [modifier.0];
    let mut list =
        vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(&modifiers);
    let mut external = vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut view_formats =
        vk::ImageFormatListCreateInfo::default().view_formats(&shape.view_formats);
    let mut info = vk::ImageCreateInfo::default()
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
        .push_next(&mut external)
        .push_next(&mut list);
    if !shape.view_formats.is_empty() {
        info = info.push_next(&mut view_formats);
    }
    let device = &shared.device;
    // SAFETY: the query above reported the shape, modifier and extent as exportable; the
    // create info lives on this frame.
    let image = unsafe { device.create_image(&info, None) }
        .map_err(|e| shared.allocation_error("vkCreateImage(export)", e, CATEGORY))?;
    let exporting = Exporting {
        shared,
        image,
        memory: vk::DeviceMemory::null(),
    };
    exporting.export(format, modifier, planes, extent)
}

/// True if images of `shape` with `modifier` and `extent` can be exported as dma-bufs; the
/// error of a query that failed for another reason than the shape (out of memory: CP-M5b-2
/// I1-2, a start failure of the client-format check).
fn exportable(
    shared: &DeviceShared,
    shape: &ImportShape,
    modifier: Modifier,
    extent: (u32, u32),
) -> Result<bool, ExportError> {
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
        shared
            .instance
            .get_physical_device_image_format_properties2(shared.physical, &info, &mut properties)
    };
    let supported = query_verdict(result, |e| shared.allocation_error(QUERY, e, CATEGORY))?;
    let max = properties.image_format_properties.max_extent;
    let exportable = external
        .external_memory_properties
        .external_memory_features
        .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE);
    Ok(supported && exportable && extent.0 <= max.width && extent.1 <= max.height)
}

/// The image format query of an export.
const QUERY: &str = "vkGetPhysicalDeviceImageFormatProperties2(export)";

/// What the export query's `result` says: whether the shape is supported (a query that
/// fails with `FORMAT_NOT_SUPPORTED` says no), or the error `error` makes of another failure.
fn query_verdict(
    result: ash::prelude::VkResult<()>,
    error: impl FnOnce(vk::Result) -> GpuError,
) -> Result<bool, ExportError> {
    match result {
        Ok(()) => Ok(true),
        Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) => Ok(false),
        Err(e) => Err(error(e).into()),
    }
}

/// An exporting image and its memory, destroyed when the export is done or fails.
struct Exporting<'s> {
    shared: &'s DeviceShared,
    image: vk::Image,
    memory: vk::DeviceMemory,
}

impl Exporting<'_> {
    /// Allocates and binds exportable memory, and takes its fd and the layout of the
    /// image's `planes` memory planes.
    fn export(
        mut self,
        format: Fourcc,
        modifier: Modifier,
        planes: u32,
        extent: (u32, u32),
    ) -> Result<ExportedDmabuf, ExportError> {
        let shared = self.shared;
        let device = &shared.device;
        // SAFETY: the image was created on this device.
        let requirements = unsafe { device.get_image_memory_requirements(self.image) };
        let memory_type = device_local_type(shared, requirements.memory_type_bits)
            .ok_or(GpuError::OutOfMemory { category: CATEGORY })?;
        let mut export = vk::ExportMemoryAllocateInfo::default()
            .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(self.image);
        let allocate = vk::MemoryAllocateInfo::default()
            .allocation_size(requirements.size)
            .memory_type_index(memory_type)
            .push_next(&mut export)
            .push_next(&mut dedicated);
        // SAFETY: the allocate info lives on this frame; the memory type is one the image
        // accepts.
        self.memory = unsafe { device.allocate_memory(&allocate, None) }
            .map_err(|e| shared.allocation_error("vkAllocateMemory(export)", e, CATEGORY))?;
        // SAFETY: the memory is a new dedicated allocation for this image, bound once.
        unsafe { device.bind_image_memory(self.image, self.memory, 0) }
            .map_err(|e| shared.allocation_error("vkBindImageMemory(export)", e, CATEGORY))?;
        let fd_info = vk::MemoryGetFdInfoKHR::default()
            .memory(self.memory)
            .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
        // SAFETY: the memory was allocated exportable as a dma-buf.
        let raw = unsafe { shared.memory_fd.get_memory_fd(&fd_info) }
            .map_err(|e| shared.allocation_error("vkGetMemoryFdKHR", e, CATEGORY))?;
        // SAFETY: vkGetMemoryFdKHR returns a new fd that the caller owns.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let layouts = (0..planes)
            .map(|plane| {
                let aspect = memory_plane(plane).ok_or(ExportError::Unsupported)?;
                // SAFETY: the image is a DRM-modifier image with this many memory planes
                // (the modifier's), bound to memory.
                let layout = unsafe {
                    device.get_image_subresource_layout(
                        self.image,
                        vk::ImageSubresource {
                            aspect_mask: aspect,
                            mip_level: 0,
                            array_layer: 0,
                        },
                    )
                };
                let offset = u32::try_from(layout.offset).map_err(|_| ExportError::Unsupported)?;
                let pitch =
                    u32::try_from(layout.row_pitch).map_err(|_| ExportError::Unsupported)?;
                Ok((offset, pitch))
            })
            .collect::<Result<Vec<_>, ExportError>>()?;
        let size = rustix::fs::seek(&fd, rustix::fs::SeekFrom::End(0))
            .map_err(|_| ExportError::Unsupported)?;
        Ok(ExportedDmabuf {
            fd,
            extent,
            format,
            modifier,
            planes: layouts,
            size,
        })
    }
}

impl Drop for Exporting<'_> {
    fn drop(&mut self) {
        let device = &self.shared.device;
        // SAFETY: no submission used the image; its fd (if taken) holds the buffer object.
        unsafe { device.destroy_image(self.image, None) };
        // SAFETY: as above; a null handle (an allocation that failed) is ignored.
        unsafe { device.free_memory(self.memory, None) };
    }
}

/// The aspect of memory plane `plane` of a DRM-modifier image.
fn memory_plane(plane: u32) -> Option<vk::ImageAspectFlags> {
    [
        vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_1_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_2_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_3_EXT,
    ]
    .get(usize::try_from(plane).ok()?)
    .copied()
}

/// A device-local memory type of `bits`, or any of them.
fn device_local_type(shared: &DeviceShared, bits: u32) -> Option<u32> {
    // SAFETY: a query on a live instance.
    let properties = unsafe {
        shared
            .instance
            .get_physical_device_memory_properties(shared.physical)
    };
    let types = &properties.memory_types[..properties.memory_type_count as usize];
    let allowed = |i: &usize| bits & (1 << i) != 0;
    (0..types.len())
        .filter(allowed)
        .find(|&i| {
            types[i]
                .property_flags
                .contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
        })
        .or_else(|| (0..types.len()).find(allowed))
        .and_then(|i| u32::try_from(i).ok())
}

#[cfg(test)]
mod tests {
    use ash::vk;

    use super::{CATEGORY, ExportError, QUERY, query_verdict};
    use crate::error::GpuError;

    /// CP-M5b-2 I1-2: the export query refuses a shape it does not support (not exported),
    /// and its other failures are errors: out of memory (host or device) is the check's
    /// `OutOfMemory`, a start failure, not an unsupported pair.
    #[test]
    fn the_export_query_keeps_why_it_failed() {
        let verdict = |result| query_verdict(result, |e| GpuError::allocation(QUERY, e, CATEGORY));
        assert!(matches!(verdict(Ok(())), Ok(true)));
        assert!(matches!(
            verdict(Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED)),
            Ok(false)
        ));
        for oom in [
            vk::Result::ERROR_OUT_OF_HOST_MEMORY,
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ] {
            let failed = verdict(Err(oom));
            assert!(
                matches!(failed, Err(ExportError::Gpu(GpuError::OutOfMemory { .. }))),
                "{oom:?}: {failed:?}"
            );
        }
    }
}

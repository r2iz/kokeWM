// SPDX-License-Identifier: GPL-3.0-or-later
//! Images that the host fills by itself (`VK_EXT_host_image_copy`), without staging memory
//! and without a copy on the queue. Optional: where it does not suit, an image is filled by
//! an upload as ever.
//!
//! - Only for the compositor's own pixels. The driver reads the source inside its call, so a
//!   client's pool, which may fault or change meanwhile, must not be one.
//! - Only for a format whose images the device samples as fast with the extra usage as without
//!   (`optimalDeviceAccess`): it may cost an image its compression, and a texture is sampled
//!   far more often than filled. Mesa on the Arc A770 says no for every format of
//!   [`ImageFormat`] (measured with 26.3.3), so there every texture is uploaded.
//! - Only for a new image, which no submission uses yet. Its first submission makes the
//!   host's writes visible to the device.

use std::rc::Rc;

use ash::{ext, vk};

use super::{Image, ImageDesc, ImageFormat, ImageUsage};
use crate::barrier::ImageUse;
use crate::device::DeviceShared;
use crate::error::{ContractError, GpuError};
use crate::pipeline::vk_image_format;

/// The usage of the textures that the host fills: later pixels still come by uploads.
const USAGE: ImageUsage = ImageUsage {
    sampled: true,
    render_target: false,
    upload_dst: true,
    copy_src: false,
};

/// The host image copies of a device that has them.
pub(crate) struct HostCopies {
    device: ext::host_image_copy::Device,
    /// The formats whose textures the device samples as fast when the host may fill them.
    formats: Vec<ImageFormat>,
}

impl HostCopies {
    /// Of `device`, which was created with the extension and its feature.
    pub(crate) fn new(
        instance: &ash::Instance,
        physical: vk::PhysicalDevice,
        device: &ash::Device,
    ) -> Self {
        Self {
            device: ext::host_image_copy::Device::new(instance, device),
            formats: ImageFormat::ALL
                .into_iter()
                .filter(|&f| is_optimal(instance, physical, f))
                .collect(),
        }
    }

    /// Whether an image of `d` is better filled by the host than by an upload.
    pub(crate) fn suit(&self, d: &ImageDesc) -> bool {
        d.usage == USAGE && d.mip_levels == 1 && self.formats.contains(&d.format)
    }
}

/// Whether the device samples a texture of `format` as fast when the host may fill it.
fn is_optimal(instance: &ash::Instance, physical: vk::PhysicalDevice, format: ImageFormat) -> bool {
    let mut performance = vk::HostImageCopyDevicePerformanceQueryEXT::default();
    let mut properties = vk::ImageFormatProperties2::default().push_next(&mut performance);
    let info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(vk_image_format(format))
        .ty(vk::ImageType::TYPE_2D)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(USAGE.vk() | vk::ImageUsageFlags::HOST_TRANSFER_EXT);
    // SAFETY: a query on a live instance (core in Vulkan 1.1) of a device that supports the
    // extension of the chained structure; the chain lives on this frame.
    let supported = unsafe {
        instance.get_physical_device_image_format_properties2(physical, &info, &mut properties)
    };
    supported.is_ok() && performance.optimal_device_access != 0
}

/// A new image of `d` (one mip level) that holds the pixels of `src`, rows of `stride` bytes,
/// ready to be sampled.
pub(crate) fn create_filled(
    shared: &Rc<DeviceShared>,
    copies: &HostCopies,
    d: &ImageDesc,
    src: &[u8],
    stride: u32,
) -> Result<Image, GpuError> {
    let row_length = row_length(d, src.len(), stride)?;
    let image = super::create(shared, d, vk::ImageUsageFlags::HOST_TRANSFER_EXT)?;
    let layout = ImageUse::Sampled.layout();
    let transition = vk::HostImageLayoutTransitionInfoEXT::default()
        .image(image.handle())
        .old_layout(vk::ImageLayout::UNDEFINED)
        .new_layout(layout)
        .subresource_range(image.levels().vk());
    // SAFETY: the image is new, bound to its memory and has the host transfer usage and the
    // usage of the layout, which is one that the device's host copies write (checked when the
    // extension was enabled).
    unsafe { copies.device.transition_image_layout(&[transition]) }
        .map_err(|e| shared.allocation_error("vkTransitionImageLayoutEXT", e, d.category))?;
    let regions = [vk::MemoryToImageCopyEXT::default()
        .host_pointer(src.as_ptr().cast())
        .memory_row_length(row_length)
        .image_subresource(vk::ImageSubresourceLayers {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            mip_level: 0,
            base_array_layer: 0,
            layer_count: 1,
        })
        .image_extent(vk::Extent3D {
            width: d.width,
            height: d.height,
            depth: 1,
        })];
    let copy = vk::CopyMemoryToImageInfoEXT::default()
        .dst_image(image.handle())
        .dst_image_layout(layout)
        .regions(&regions);
    // SAFETY: the image is in this layout and no submission uses it; the region is the whole
    // image, and `src` holds every row of it at this row length (`row_length`), borrowed for
    // the call.
    unsafe { copies.device.copy_memory_to_image(&copy) }
        .map_err(|e| shared.allocation_error("vkCopyMemoryToImageEXT", e, d.category))?;
    image.state().left_by_host(ImageUse::Sampled);
    Ok(image)
}

/// The texels from a row of the source to the next, if `len` bytes at `stride` hold an image
/// of `d`.
fn row_length(d: &ImageDesc, len: usize, stride: u32) -> Result<u32, ContractError> {
    let pixel = d.format.pixel_bytes();
    let row = u64::from(d.width) * u64::from(pixel);
    if !stride.is_multiple_of(pixel) || u64::from(stride) < row {
        return Err(ContractError::OutOfBounds {
            what: "upload stride",
        });
    }
    let end = u64::from(d.height.saturating_sub(1)) * u64::from(stride) + row;
    if end > len as u64 {
        return Err(ContractError::OutOfBounds {
            what: "upload source",
        });
    }
    Ok(stride / pixel)
}

#[cfg(test)]
mod tests {
    use super::{USAGE, row_length};
    use crate::image::{ImageDesc, ImageFormat};
    use crate::memory::MemoryCategory;

    #[test]
    fn a_source_holds_every_row_at_whole_texels() {
        let desc = |format| ImageDesc {
            width: 5,
            height: 3,
            format,
            usage: USAGE,
            opaque: false,
            category: MemoryCategory::CompositorTexture,
            mip_levels: 1,
        };
        let row_length = |d: &ImageDesc, len, stride| row_length(d, len, stride).ok();
        let rgba = desc(ImageFormat::Rgba8Unorm);
        assert_eq!(row_length(&rgba, 60, 20), Some(5));
        assert_eq!(row_length(&rgba, 68, 24), Some(6), "the last row alone");
        assert_eq!(row_length(&rgba, 67, 24), None, "a byte short");
        assert_eq!(row_length(&rgba, 60, 16), None, "less than a row");
        assert_eq!(row_length(&rgba, 100, 22), None, "half a texel");
        let mask = desc(ImageFormat::R8Unorm);
        assert_eq!(row_length(&mask, 19, 7), Some(7));
    }
}

#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use super::{USAGE, create_filled};
    use crate::image::{ImageDesc, ImageFormat, ImageUsage};
    use crate::memory::MemoryCategory;
    use crate::submit::{Input, PxRect};
    use crate::testing::{FENCE_WAIT, GpuTestEnv};

    /// Host copies whether or not the device samples such images as fast (which decides only
    /// whether they are used): the first submission reads what the host wrote, and an upload
    /// then replaces a part of it. Without the extension nothing is made by them.
    #[test]
    fn an_image_that_the_host_filled_holds_its_pixels() {
        let env = GpuTestEnv::new("an_image_that_the_host_filled_holds_its_pixels");
        let device = env.device();
        let copies = device.0.host_copies.as_ref();
        println!(
            "host image copies: {:?}",
            copies.map(|copies| &copies.formats)
        );
        for format in ImageFormat::ALL {
            let desc = ImageDesc {
                width: 61,
                height: 37,
                format,
                usage: USAGE,
                opaque: false,
                category: MemoryCategory::CompositorTexture,
                mip_levels: 1,
            };
            let pixel = format.pixel_bytes();
            let (row, stride) = (61 * pixel, 64 * pixel);
            // Half floats without NaNs, whose bits a copy need not keep.
            let src: Vec<u8> = (0..stride * 37).map(|i| (i * 7 % 0x7b) as u8).collect();
            let made = device.image_from_pixels(&desc, &src, stride).is_some();
            assert_eq!(made, copies.is_some_and(|c| c.suit(&desc)), "{format:?}");
            let Some(copies) = copies else {
                continue;
            };
            let readable = ImageDesc {
                usage: ImageUsage {
                    copy_src: true,
                    ..USAGE
                },
                ..desc
            };
            let image = create_filled(&device.0, copies, &readable, &src, stride)
                .unwrap_or_else(|e| panic!("{format:?}: {e}"));
            let whole = PxRect {
                x: 0,
                y: 0,
                width: 61,
                height: 37,
            };
            let part = PxRect {
                x: 9,
                y: 30,
                width: 20,
                height: 5,
            };
            let newer = vec![1; src.len()];
            let mut s = device.begin_submission().expect("a slot");
            let first = s
                .copy_to_host(Input::Image(&image), whole)
                .expect("the copy out");
            let fence = s.submit().expect("submit");
            assert_eq!(fence.wait_blocking(FENCE_WAIT).ok(), Some(true));
            let mut s = device.begin_submission().expect("a slot");
            s.upload(&image, &[part], &newer, stride)
                .expect("an upload");
            let second = s
                .copy_to_host(Input::Image(&image), whole)
                .expect("the copy out");
            let fence = s.submit().expect("submit");
            assert_eq!(fence.wait_blocking(FENCE_WAIT).ok(), Some(true));

            let mut expected: Vec<u8> = src
                .chunks_exact(stride as usize)
                .flat_map(|line| &line[..row as usize])
                .copied()
                .collect();
            assert!(
                first.bytes().expect("complete") == expected,
                "{format:?}: what the host wrote"
            );
            for y in 30..35u32 {
                let from = (y * row + 9 * pixel) as usize;
                expected[from..from + (20 * pixel) as usize].fill(1);
            }
            assert!(
                second.bytes().expect("complete") == expected,
                "{format:?}: the upload over it"
            );
        }
        env.finish();
    }
}

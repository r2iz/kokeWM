// SPDX-License-Identifier: GPL-3.0-or-later
//! Linear NV12 in independent, zero-offset Y and UV dma-bufs on Apple GPUs.
//! Keep the original picture size on the luma handle for cropping. Each underlying
//! Vulkan image has its own dimensions, BO identity, implicit fences and retirement.
use super::{
    DeviceShared, DmabufDesc, ForeignImage, ForeignUsage, ImportError, ImportShape, Modifier,
    ModifierInfo, Rc, format, import_checked, import_extent, layout, modifier_properties, plane_bo,
    vk,
};

fn plane_shape(format: vk::Format) -> ImportShape {
    ImportShape {
        format,
        flags: vk::ImageCreateFlags::empty(),
        usage: vk::ImageUsageFlags::SAMPLED,
        view_formats: Vec::new(),
    }
}

/// Probe single-plane images independently of the multi-planar NV12 format.
pub(crate) fn probe(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    driver: &str,
) -> Option<[(u32, u32); 2]> {
    if !matches!(driver, "Borealis" | "Honeykrisp") {
        return None;
    }
    let limit = |format| {
        let features = vk::FormatFeatureFlags::SAMPLED_IMAGE
            | vk::FormatFeatureFlags::SAMPLED_IMAGE_FILTER_LINEAR;
        modifier_properties(instance, physical, format)
            .iter()
            .find(|p| {
                p.drm_format_modifier == Modifier::LINEAR.0
                    && p.drm_format_modifier_plane_count == 1
                    && p.drm_format_modifier_tiling_features.contains(features)
            })?;
        import_extent(instance, physical, &plane_shape(format), Modifier::LINEAR)
    };
    Some([limit(vk::Format::R8_UNORM)?, limit(vk::Format::R8G8_UNORM)?])
}

pub(super) fn import(
    shared: &Rc<DeviceShared>,
    d: &DmabufDesc<'_>,
    awaited: bool,
    info: ModifierInfo,
    limits: [(u32, u32); 2],
) -> Result<ForeignImage, ImportError> {
    let size = (d.width, d.height);
    if d.width == 0 || d.height == 0 || d.width > info.max_extent.0 || d.height > info.max_extent.1
    {
        return Err(ImportError::TooLarge);
    }
    let extent = layout::image_extent(d.format, size);
    if extent.0 > info.max_extent.0 || extent.1 > info.max_extent.1 {
        return Err(ImportError::TooLarge);
    }
    let colors = format::color_planes(d.format);
    let prepare = |i: usize| {
        let plane = &d.planes[i];
        let color = colors[i];
        let (width, height) = color.extent(extent);
        if width > limits[i].0 || height > limits[i].1 {
            return Err(ImportError::TooLarge);
        }
        let mut desc = DmabufDesc {
            width,
            height,
            planes: std::slice::from_ref(plane),
            ..*d
        };
        let bo = plane_bo(&desc)?;
        layout::check_split_plane(
            color,
            extent,
            plane.stride,
            bo.size,
            u32::try_from(i).expect("plane index"),
        )?;
        if i == 0 {
            (desc.width, desc.height) = size;
        }
        Ok((desc, bo, (width, height), plane_shape(color.view)))
    };
    let (y, y_bo, y_size, y_shape) = prepare(0)?;
    let (uv, uv_bo, uv_size, uv_shape) = prepare(1)?;
    let mut image = import_checked(
        shared,
        &y,
        y_bo,
        ForeignUsage::Sampled,
        awaited,
        y_size,
        y_shape,
        None,
    )?;
    let chroma = import_checked(
        shared,
        &uv,
        uv_bo,
        ForeignUsage::Sampled,
        awaited,
        uv_size,
        uv_shape,
        None,
    )?;
    Rc::get_mut(&mut image.0).expect("new luma image").chroma = Some(chroma);
    Ok(image)
}

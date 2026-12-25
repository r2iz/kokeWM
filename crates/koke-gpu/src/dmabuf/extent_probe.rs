// SPDX-License-Identifier: GPL-3.0-or-later
//! Probe (dog3 E2, exploratory): what the driver does with a 4:2:0 dmabuf of odd extent when
//! koke-gpu's extent rule of the time (the refusal of odd 4:2:0 extents, since replaced by
//! the even image of `layout::check_planes`) is skipped, and with the extent rounded up to
//! even over a client's tight layout (the overlap check skipped too).
//! Allocations and imports only, no draw. Each case prints one `PROBE|` line.

use std::os::fd::AsFd;

use ash::vk;

use super::{
    DmabufDesc, DmabufPlane, ForeignImage, ForeignImageInner, ForeignUsage, ImportShape,
    PartialImport, create_plane_view, import_memory, layout, plane_bo, supported,
};
use crate::device::DeviceShared;
use crate::format::{self, Fourcc, Modifier};
use crate::memory::MemoryCategory;
use crate::testing::{GbmUsage, GpuTestEnv};

/// The import of `d` as `import_shaped` makes it, without the extent rule and, unless
/// `check_layout`, without the layout checks: the step that failed and its error.
fn raw_import(
    shared: &std::rc::Rc<DeviceShared>,
    d: &DmabufDesc<'_>,
    check_layout: bool,
) -> Result<(ForeignImage, u64), String> {
    let usage = ForeignUsage::Sampled;
    let info = supported(&shared.formats, d, usage).map_err(|e| format!("table: {e}"))?;
    let shape = ImportShape::of(d.format, usage).ok_or("no shape")?;
    if d.planes.len() as u32 != info.planes {
        return Err("plane count".into());
    }
    let bo = plane_bo(d).map_err(|e| format!("plane_bo: {e}"))?;
    if check_layout {
        let spans: Vec<_> = d
            .planes
            .iter()
            .map(|p| layout::PlaneSpan {
                offset: p.offset,
                stride: p.stride,
            })
            .collect();
        layout::check_planes(d.format, d.modifier, (d.width, d.height), &spans, bo.size)
            .map_err(|e| format!("check_planes: {e}"))?;
    }
    let category = MemoryCategory::ImportedDmabuf;
    let dmabuf = d.planes[0]
        .fd
        .try_clone_to_owned()
        .map_err(|e| e.to_string())?;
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
    let create_info = vk::ImageCreateInfo::default()
        .flags(shape.flags)
        .image_type(vk::ImageType::TYPE_2D)
        .format(shape.format)
        .extent(vk::Extent3D {
            width: d.width,
            height: d.height,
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
        .push_next(&mut explicit)
        .push_next(&mut view_formats);
    let device = &shared.device;
    // SAFETY: a probe: the create info lives on this frame; the extent rule is skipped on
    // purpose, which validation reports.
    let image = unsafe { device.create_image(&create_info, None) }
        .map_err(|e| format!("vkCreateImage: {e:?}"))?;
    let mut partial = PartialImport {
        shared,
        image,
        memory: vk::DeviceMemory::null(),
        views: Vec::new(),
    };
    // SAFETY: the image was created on this device.
    let required = unsafe { device.get_image_memory_requirements(image) }.size;
    let (memory, bytes) = import_memory(shared, image, &dmabuf, bo.size, category)
        .map_err(|e| format!("import_memory (requires {required}, bo {}): {e}", bo.size))?;
    partial.memory = memory;
    // SAFETY: a new dedicated import, bound once.
    unsafe { device.bind_image_memory(image, memory, 0) }
        .map_err(|e| format!("vkBindImageMemory: {e:?}"))?;
    for (i, plane) in format::color_planes(d.format).iter().enumerate() {
        let view = create_plane_view(device, image, i as u32, plane.view)
            .map_err(|e| format!("vkCreateImageView(plane {i}): {e:?}"))?;
        partial.views.push(view);
    }
    let views = partial.finish();
    let image = ForeignImage(std::rc::Rc::new(ForeignImageInner {
        shared: std::rc::Rc::clone(shared),
        bo: bo.id,
        image,
        views,
        memory,
        dmabuf: Some(dmabuf),
        size: (d.width, d.height),
        extent: (d.width, d.height),
        format: d.format,
        modifier: d.modifier,
        usage,
        awaited: false,
        vk_format: shape.format,
        state: std::rc::Rc::default(),
        bo_state: shared.foreign_bo_state(bo.id),
        counted: Some(shared.census.track_bytes(category.census_key(), bytes)),
        plane_views_counted: Vec::new(),
        scanout_copy: None,
        fillable: false,
    }));
    Ok((image, required))
}

fn mod_name(m: Modifier) -> &'static str {
    match m {
        Modifier::LINEAR => "LINEAR",
        Modifier::I915_X_TILED => "X_TILED",
        Modifier::I915_Y_TILED => "Y_TILED",
        Modifier::I915_4_TILED => "4_TILED",
        Modifier::I915_4_TILED_DG2_RC_CCS => "4_TILED_DG2_RC_CCS",
        Modifier::I915_4_TILED_DG2_RC_CCS_CC => "4_TILED_DG2_RC_CCS_CC",
        Modifier::I915_4_TILED_DG2_MC_CCS => "4_TILED_DG2_MC_CCS",
        _ => "?",
    }
}

/// The validation messages new since `seen`, as one line.
fn new_messages(env: &GpuTestEnv, seen: &mut usize) -> String {
    let all = env.device().diagnostics().messages();
    let fresh: Vec<String> = all[*seen..]
        .iter()
        .filter(|m| m.id_name != "Loader Message")
        .map(|m| {
            let text: String = m.text.chars().take(160).collect();
            format!("[{:?}] {}: {text}", m.severity, m.id_name)
        })
        .collect();
    *seen = all.len();
    if fresh.is_empty() {
        "no validation message".into()
    } else {
        fresh.join(" || ")
    }
}

const ODD: [(u32, u32); 10] = [
    (853, 480),
    (427, 240),
    (641, 361),
    (639, 359),
    (321, 181),
    (1, 1),
    (3, 3),
    (240, 135),
    (720, 405),
    (1366, 767),
];

/// Driver behavior for odd 4:2:0 extents: (a) the device's own export of the even extent
/// described as the odd crop, (b) a tight LINEAR layout on a carrier BO at the odd extent,
/// (c) the same tight layout imported as the extent rounded up to even (the Y plane's padding
/// row then lies on the CbCr plane's first row).
#[test]
#[ignore = "exploratory probe (dog3 E2 driver side), run by name"]
fn probe_e2_driver_odd_420_extents() {
    let mut env = GpuTestEnv::new("probe_e2_driver_odd_420_extents");
    let shared = std::rc::Rc::clone(&env.device().0);
    let mut seen = env.device().diagnostics().messages().len();
    let carrier = env.buffers().allocate(
        4096,
        4096,
        Fourcc::XRGB8888,
        Modifier::LINEAR,
        GbmUsage::Rendering,
    );
    for fourcc in [Fourcc::NV12, Fourcc::P010] {
        let bpc = if fourcc == Fourcc::P010 { 2 } else { 1 };
        let modifiers: Vec<_> = shared
            .formats
            .sample_modifiers(fourcc)
            .iter()
            .map(|m| (m.modifier, m.planes))
            .collect();
        for &(modifier, planes) in &modifiers {
            for (w, h) in ODD {
                let even = (w.next_multiple_of(2), h.next_multiple_of(2));
                // (a) the export of the even extent, described as the odd crop.
                match crate::device::export::export(&shared, fourcc, modifier, planes, even) {
                    Ok(exported) => {
                        let ps = exported.planes();
                        let layout: Vec<(u32, u32)> =
                            ps.iter().map(|p| (p.offset, p.stride)).collect();
                        let mut d = exported.desc(&ps);
                        d.width = w;
                        d.height = h;
                        let r = raw_import(&shared, &d, true);
                        let req = r.as_ref().map_or(0, |(_, req)| *req);
                        println!(
                            "PROBE|E2-driver|{fourcc:?}|{}|{w}x{h}|export {}x{} planes {:?} size {}|{}|required={req}|{}",
                            mod_name(modifier),
                            even.0,
                            even.1,
                            layout,
                            exported.size(),
                            r.as_ref()
                                .map_or_else(|e| format!("FAIL|{e}"), |_| "PASS".into()),
                            new_messages(&env, &mut seen)
                        );
                        drop(r);
                    }
                    Err(e) => println!(
                        "PROBE|E2-driver|{fourcc:?}|{}|{w}x{h}|export|NOALLOC|{e}",
                        mod_name(modifier)
                    ),
                }
                if modifier != Modifier::LINEAR {
                    continue;
                }
                // (b), (c): a client's tight LINEAR layout: Y rows of w, CbCr right after h
                // rows, (w+1)/2 pairs of (h+1)/2 rows.
                let y_stride = w * bpc;
                let uv_stride = w.div_ceil(2) * 2 * bpc;
                let uv_offset = y_stride * h;
                let ps = [
                    DmabufPlane {
                        fd: carrier.fd(),
                        offset: 0,
                        stride: y_stride,
                    },
                    DmabufPlane {
                        fd: carrier.fd(),
                        offset: uv_offset,
                        stride: uv_stride,
                    },
                ];
                for (name, extent, check) in [
                    ("tight, odd extent", (w, h), true),
                    ("tight, rounded to even", even, false),
                    ("tight, rounded to even, layout checked", even, true),
                ] {
                    let d = DmabufDesc {
                        width: extent.0,
                        height: extent.1,
                        format: fourcc,
                        modifier,
                        planes: &ps,
                    };
                    let r = raw_import(&shared, &d, check);
                    let req = r.as_ref().map_or(0, |(_, req)| *req);
                    println!(
                        "PROBE|E2-driver|{fourcc:?}|LINEAR|{w}x{h}|{name} as {}x{} [0/{y_stride} {uv_offset}/{uv_stride}]|{}|required={req}|{}",
                        extent.0,
                        extent.1,
                        r.as_ref()
                            .map_or_else(|e| format!("FAIL|{e}"), |_| "PASS".into()),
                        new_messages(&env, &mut seen)
                    );
                    drop(r);
                }
            }
            env.settle();
        }
    }
    let _ = carrier.fd().as_fd();
    drop(carrier);
    drop(shared);
    // Validation errors are the probe's findings, not a failure: the device is destroyed
    // without the check of `finish`.
    let diagnostics = env.destroy_device();
    println!(
        "PROBE|E2-driver|end|validation errors={}",
        diagnostics.error_count()
    );
}

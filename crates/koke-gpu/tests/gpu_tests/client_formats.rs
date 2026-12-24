// SPDX-License-Identifier: GPL-3.0-or-later
//! The client formats of M5b (m5b-plan D0, D3's format table and plane model): RGB10 client
//! buffers sampled to their codes, the YCbCr imports with their plane views, the layout
//! checks on real dma-bufs, and the start-up check of the client formats.

use koke_gpu::testing::{GbmUsage, GpuTestEnv, export_dmabuf};
use koke_gpu::{
    CheckOutcome, ContractError, DmabufPlane, Filter, ForeignUsage, Fourcc, GpuError, ImageFormat,
    ImportError, Input, Load, Modifier, PxRect, SamplePath, Target, census_keys,
};

use super::support::{
    DG2_MODIFIERS, Pipelines, full, image_desc, nvidia, quad, rgb_modifiers, wait,
};
use super::{half_to_f32, usage};

const X_TILED: Modifier = Modifier(0x0100_0000_0000_0001);
const TILE4: Modifier = Modifier(0x0100_0000_0000_0009);
/// The modifiers ANV gives NV12 and P010 on DG2 (m5b Y0a), the YUV candidates (J-2534).
const YUV_MODIFIERS: [(&str, Modifier); 3] = [
    ("LINEAR", Modifier::LINEAR),
    ("X_TILED", X_TILED),
    ("4_TILED", TILE4),
];

fn yuv_candidates(device: &koke_gpu::GpuDevice) -> Vec<(String, Modifier)> {
    let sample = device.formats().sample_modifiers(Fourcc::NV12);
    if matches!(device.info().driver.as_str(), "Borealis" | "Honeykrisp") {
        // Apple GPUs must support LINEAR. X_TILED and 4_TILED are Intel layouts.
        return vec![("LINEAR".to_owned(), Modifier::LINEAR)];
    }
    if nvidia(device) {
        sample
            .iter()
            .map(|m| {
                let name = if m.modifier == Modifier::LINEAR {
                    "LINEAR".to_owned()
                } else {
                    format!("{:#x}", m.modifier.0)
                };
                (name, m.modifier)
            })
            .collect()
    } else {
        YUV_MODIFIERS
            .iter()
            .map(|&(name, m)| (name.to_owned(), m))
            .collect()
    }
}

fn yuv_modifiers(device: &koke_gpu::GpuDevice) -> Vec<(String, Modifier)> {
    yuv_candidates(device)
}

const RGB10: [Fourcc; 4] = [
    Fourcc::ARGB2101010,
    Fourcc::XRGB2101010,
    Fourcc::ABGR2101010,
    Fourcc::XBGR2101010,
];

#[test]
fn format_table_lists_yuv_sample_modifiers() {
    let env = GpuTestEnv::new("format_table_lists_yuv_sample_modifiers");
    let table = env.device().formats();
    for format in [Fourcc::NV12, Fourcc::P010] {
        for (name, modifier) in yuv_modifiers(env.device()) {
            let info = table
                .sample_modifiers(format)
                .iter()
                .find(|m| m.modifier == modifier)
                .unwrap_or_else(|| panic!("{format:?} lacks {name}: {table:?}"));
            assert_eq!(info.planes, 2, "{format:?} {name}");
            assert!(info.max_extent.0 >= 4096 && info.max_extent.1 >= 4096);
        }
        assert!(table.render_modifiers(format).is_empty(), "{format:?}");
    }
    env.finish();
}

/// Every NV12 and P010 import of the three modifiers has a view per color plane, counted as
/// `gpu.image.plane_views` until it is gone (m5b-plan 4.10).
#[test]
fn yuv_imports_have_their_plane_views_all_modifiers() {
    let mut env = GpuTestEnv::new("yuv_imports_have_their_plane_views_all_modifiers");
    let baseline = env.baseline();
    for format in [Fourcc::NV12, Fourcc::P010] {
        for (name, modifier) in yuv_modifiers(env.device()) {
            for extent in [(16, 16), (16, 10), (1920, 1080)] {
                let case = format!("{format:?} {name} {extent:?}");
                let buffer = export_dmabuf(env.device(), format, modifier, 2, extent);
                let planes = buffer.planes();
                let image = env
                    .device()
                    .import_dmabuf(&buffer.desc(&planes), ForeignUsage::Sampled)
                    .unwrap_or_else(|e| panic!("{case}: {e}"));
                assert_eq!(image.size(), extent, "{case}");
                if modifier.is_nvidia_block_linear_uncompressed() && extent == (16, 16) {
                    let mut wrong = buffer.planes();
                    wrong[1].stride += 64;
                    assert!(
                        matches!(
                            env.device()
                                .import_dmabuf(&buffer.desc(&wrong), ForeignUsage::Sampled),
                            Err(ImportError::PlaneLayout | ImportError::BufferTooSmall { .. })
                        ),
                        "{case}: never reinterpret a different chroma pitch"
                    );
                }
                assert_eq!(
                    env.census()
                        .snapshot()
                        .count(census_keys::IMAGE_PLANE_VIEWS),
                    2,
                    "{case}"
                );
                assert!(
                    matches!(
                        env.device()
                            .import_dmabuf(&buffer.desc(&planes), ForeignUsage::RenderTarget),
                        Err(ImportError::UnsupportedModifier { .. })
                    ),
                    "{case}: a YUV render target"
                );
                drop(image);
                env.settle();
            }
        }
    }
    env.assert_back_to(&baseline);
    env.finish();
}

/// The YCbCr imports refuse, with typed errors, a modifier the format table does not give
/// them (RC_CCS_CC on a real two-plane BO, and MC_CCS, which kokeWM never takes) and a plane
/// count that is not the modifier's; the available YUV modifiers import
/// (`yuv_imports_have_their_plane_views_all_modifiers`). The YCbCr half of the M1b import
/// test `import_rejects_unknown_modifier_and_plane_mismatch` (m5b-plan D3).
#[test]
fn yuv_imports_refuse_the_modifiers_and_planes_they_do_not_take() {
    let env = GpuTestEnv::new("yuv_imports_refuse_the_modifiers_and_planes_they_do_not_take");
    let device = env.device();
    let ccs_cc = super::support::two_plane_buffer(device);
    let ccs_planes = ccs_cc.planes();
    let mc_ccs = Modifier(0x0100_0000_0000_000b);
    for format in [Fourcc::NV12, Fourcc::P010] {
        let mut on_ccs_cc = ccs_cc.desc(&ccs_planes);
        on_ccs_cc.format = format;
        on_ccs_cc.modifier = DG2_MODIFIERS[3].1;
        let refused = device.import_dmabuf(&on_ccs_cc, ForeignUsage::Sampled);
        assert!(
            matches!(refused, Err(ImportError::UnsupportedModifier { format: f, .. }) if f == format),
            "{format:?} RC_CCS_CC: {refused:?}"
        );
        let buffer = export_dmabuf(device, format, Modifier::LINEAR, 2, (64, 64));
        let planes = buffer.planes();
        let mut on_mc_ccs = buffer.desc(&planes);
        on_mc_ccs.modifier = mc_ccs;
        let refused = device.import_dmabuf(&on_mc_ccs, ForeignUsage::Sampled);
        assert!(
            matches!(refused, Err(ImportError::UnsupportedModifier { modifier, .. }) if modifier == mc_ccs),
            "{format:?} MC_CCS: {refused:?}"
        );
        let refused = device.import_dmabuf(&buffer.desc(&planes[..1]), ForeignUsage::Sampled);
        assert!(
            matches!(
                refused,
                Err(ImportError::PlaneCount {
                    expected: 2,
                    got: 1
                })
            ),
            "{format:?} one plane: {refused:?}"
        );
    }
    env.finish();
}

/// A nonzero UV offset from a shared allocation cannot be reused as a split import.
/// Separate fds of one BO still import. Apple zero-offset planes are tested by koke-render.
#[test]
fn yuv_planes_of_one_bo_import_and_of_two_are_refused() {
    let env = GpuTestEnv::new("yuv_planes_of_one_bo_import_and_of_two_are_refused");
    for format in [Fourcc::NV12, Fourcc::P010] {
        let modifier = yuv_modifiers(env.device()).last().unwrap().1;
        let a = export_dmabuf(env.device(), format, modifier, 2, (64, 64));
        let b = export_dmabuf(env.device(), format, modifier, 2, (64, 64));
        let a_planes = a.planes();
        assert_ne!(a_planes[1].offset, 0);
        let split = [
            a_planes[0],
            DmabufPlane {
                fd: b.fd(),
                ..a_planes[1]
            },
        ];
        assert!(
            matches!(
                env.device()
                    .import_dmabuf(&a.desc(&split), ForeignUsage::Sampled),
                Err(ImportError::PlaneLayout)
            ),
            "{format:?}"
        );
        let dup = a.fd().try_clone_to_owned().expect("dup");
        let mpv = [
            a_planes[0],
            DmabufPlane {
                fd: std::os::fd::AsFd::as_fd(&dup),
                ..a_planes[1]
            },
        ];
        let image = env
            .device()
            .import_dmabuf(&a.desc(&mpv), ForeignUsage::Sampled)
            .unwrap_or_else(|e| panic!("{format:?}: two fds of one BO: {e}"));
        drop(image);
    }
    env.finish();
}

/// A failed import must not leave a half-imported frame or accept a UV allocation
/// that is only large enough when interpreted using the luma BO's size.
#[test]
fn yuv_layouts_split_nv12_rejects_short_uv_and_releases_both_images() {
    let mut env =
        GpuTestEnv::new("yuv_layouts_split_nv12_rejects_short_uv_and_releases_both_images");
    if !matches!(
        env.device().info().driver.as_str(),
        "Borealis" | "Honeykrisp"
    ) {
        env.finish();
        return;
    }
    let baseline = env.baseline();
    {
        let device = env.device();
        let storage = |size| export_dmabuf(device, Fourcc::NV12, Modifier::LINEAR, 2, size);
        let y = storage((640, 480));
        let uv = storage((640, 240));
        let small = storage((64, 64));
        let mut planes = [y.planes()[0], uv.planes()[0]];
        let import = |p: &[DmabufPlane<'_>]| device.import_awaited_dmabuf(&y.desc(p));
        let frame = import(&planes).expect("split camera frame");
        assert_eq!(frame.size(), (640, 480));
        assert!(frame.writers_awaited());
        drop(frame);
        planes[1].fd = small.fd();
        assert!(matches!(
            import(&planes),
            Err(ImportError::BufferTooSmall { .. })
        ));
        planes[1].stride = 639;
        assert!(matches!(
            import(&planes),
            Err(ImportError::Stride { plane: 1 })
        ));
        planes[1].offset = 64;
        assert!(matches!(import(&planes), Err(ImportError::PlaneLayout)));
    }
    env.assert_back_to(&baseline);
    env.finish();
}

/// An odd 4:2:0 frame in an even buffer (a WebRTC size, dog3) imports at the even extent
/// with the client's size, for every YCbCr modifier, with no validation message; one whose
/// layout cannot hold the even image (a tight odd pitch) is refused before Vulkan; a taller
/// export reads as a shorter extent with the same layout (an H.264 1088-row surface as mpv's
/// 1080 rows, m5b Y0b).
#[test]
fn yuv_extents_are_checked_before_vulkan() {
    let env = GpuTestEnv::new("yuv_extents_are_checked_before_vulkan");
    for format in [Fourcc::NV12, Fourcc::P010] {
        for (name, modifier) in yuv_modifiers(env.device()) {
            for (odd, even) in [((853, 480), (854, 480)), ((240, 135), (240, 136))] {
                let buffer = export_dmabuf(env.device(), format, modifier, 2, even);
                let planes = buffer.planes();
                let mut desc = buffer.desc(&planes);
                (desc.width, desc.height) = odd;
                let image = env
                    .device()
                    .import_dmabuf(&desc, ForeignUsage::Sampled)
                    .unwrap_or_else(|e| panic!("{format:?} {name} {odd:?}: {e}"));
                assert_eq!(
                    (image.size(), image.extent()),
                    (odd, even),
                    "{format:?} {name}"
                );
                drop(image);
            }
        }
    }
    let buffer = export_dmabuf(env.device(), Fourcc::NV12, Modifier::LINEAR, 2, (16, 10));
    let planes = buffer.planes();
    let tight = [
        DmabufPlane {
            stride: 15,
            ..planes[0]
        },
        planes[1],
    ];
    let mut odd = buffer.desc(&tight);
    (odd.width, odd.height) = (15, 9);
    assert!(matches!(
        env.device().import_dmabuf(&odd, ForeignUsage::Sampled),
        Err(ImportError::SubsampledExtent {
            width: 15,
            height: 9
        })
    ));
    let tall = export_dmabuf(
        env.device(),
        Fourcc::NV12,
        yuv_modifiers(env.device()).last().unwrap().1,
        2,
        (1920, 1088),
    );
    let tall_planes = tall.planes();
    let mut shorter = tall.desc(&tall_planes);
    shorter.height = 1080;
    let image = env
        .device()
        .import_dmabuf(&shorter, ForeignUsage::Sampled)
        .expect("1920 x 1088 read as 1920 x 1080");
    assert_eq!((image.size(), image.extent()), ((1920, 1080), (1920, 1080)));
    drop(image);
    env.finish();
}

/// A plane that is not a dma-buf is `NotDmabuf` whatever else the buffer is: an odd 4:2:0
/// frame or a modifier the device does not import would be refused as unusable, which a
/// compositor does not answer by ending the client (dog3), so the fds are checked before the
/// format table and the layout (m1a-plan F29's guard).
#[test]
fn a_plane_that_is_not_a_dmabuf_is_refused_before_the_format_and_the_layout() {
    use std::os::fd::AsFd;
    let env =
        GpuTestEnv::new("a_plane_that_is_not_a_dmabuf_is_refused_before_the_format_and_the_layout");
    let memfd = rustix::fs::memfd_create("koke-gpu-not-a-dmabuf", rustix::fs::MemfdFlags::CLOEXEC)
        .expect("memfd_create");
    rustix::fs::ftruncate(&memfd, 4 << 20).expect("ftruncate");
    let media_ccs = Modifier(0x0100_0000_0000_000b);
    for (name, modifier, extent) in [
        ("an odd 4_TILED frame", TILE4, (853, 480)),
        ("an unimported modifier", media_ccs, (64, 48)),
    ] {
        let planes = [
            DmabufPlane {
                fd: memfd.as_fd(),
                offset: 0,
                stride: 1024,
            },
            DmabufPlane {
                fd: memfd.as_fd(),
                offset: 1024 * 512,
                stride: 1024,
            },
        ];
        let desc = koke_gpu::DmabufDesc {
            width: extent.0,
            height: extent.1,
            format: Fourcc::NV12,
            modifier,
            planes: &planes,
        };
        let result = env.device().import_dmabuf(&desc, ForeignUsage::Sampled);
        assert!(
            matches!(result, Err(ImportError::NotDmabuf)),
            "{name}: {result:?}"
        );
    }
    env.finish();
}

/// A 4:2:0 frame past the device's largest extent is `TooLarge`, before the extent of its
/// image is worked out: an odd side of `u32::MAX` has no even extent to round up to.
#[test]
fn a_yuv_frame_past_the_largest_extent_is_too_large() {
    let env = GpuTestEnv::new("a_yuv_frame_past_the_largest_extent_is_too_large");
    let buffer = export_dmabuf(env.device(), Fourcc::NV12, Modifier::LINEAR, 2, (64, 48));
    let planes = buffer.planes();
    for extent in [(u32::MAX, 48), (64, u32::MAX)] {
        let mut desc = buffer.desc(&planes);
        (desc.width, desc.height) = extent;
        let result = env.device().import_dmabuf(&desc, ForeignUsage::Sampled);
        assert!(
            matches!(result, Err(ImportError::TooLarge)),
            "{extent:?}: {result:?}"
        );
    }
    drop(buffer);
    env.finish();
}

/// A CbCr plane past the BO, a short pitch and overlapping planes are refused on a real
/// dma-buf; the exact layout imports.
#[test]
fn yuv_layouts_are_checked_per_color_plane() {
    let env = GpuTestEnv::new("yuv_layouts_are_checked_per_color_plane");
    let buffer = export_dmabuf(env.device(), Fourcc::NV12, Modifier::LINEAR, 2, (64, 64));
    let planes = buffer.planes();
    let import = |planes: &[DmabufPlane<'_>]| {
        env.device()
            .import_dmabuf(&buffer.desc(planes), ForeignUsage::Sampled)
    };
    let cbcr_rows = u64::from(planes[1].stride) * 32;
    let past = u32::try_from(buffer.size() - cbcr_rows + 1).expect("a small BO");
    let short = [
        planes[0],
        DmabufPlane {
            offset: past,
            ..planes[1]
        },
    ];
    match import(&short) {
        Err(ImportError::BufferTooSmall { size, needed }) => {
            assert_eq!((size, needed), (buffer.size(), buffer.size() + 1));
        }
        other => panic!("a CbCr plane a byte past the BO: {other:?}"),
    }
    let narrow = [
        DmabufPlane {
            stride: 62,
            ..planes[0]
        },
        planes[1],
    ];
    assert!(matches!(
        import(&narrow),
        Err(ImportError::Stride { plane: 0 })
    ));
    let overlapping = [
        planes[0],
        DmabufPlane {
            offset: planes[0].offset + planes[0].stride,
            ..planes[1]
        },
    ];
    assert!(matches!(
        import(&overlapping),
        Err(ImportError::Offset { plane: 1 })
    ));
    drop(import(&planes).expect("the exported layout"));
    env.finish();
}

/// A YCbCr import is sampled through its plane views only (`Input::Plane`), and is
/// not copied to the host (its plane views have no TRANSFER_SRC on ANV).
#[test]
fn yuv_imports_are_not_used_as_rgb_images() {
    let env = GpuTestEnv::new("yuv_imports_are_not_used_as_rgb_images");
    let device = env.device();
    let buffer = export_dmabuf(device, Fourcc::NV12, Modifier::LINEAR, 2, (16, 16));
    let planes = buffer.planes();
    let yuv = device
        .import_dmabuf(&buffer.desc(&planes), ForeignUsage::Sampled)
        .expect("an NV12 import");
    let target = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("a target");
    let mut s = device.begin_submission().expect("a slot");
    let inputs = [Input::Foreign(&yuv)];
    let refused = s
        .render(
            Target::Image(&target),
            Load::Discard,
            full((16, 16)),
            &inputs,
        )
        .err();
    assert!(
        matches!(
            refused,
            Some(GpuError::Contract(ContractError::PlanarImport))
        ),
        "{refused:?}"
    );
    let copied = s.copy_to_host(Input::Foreign(&yuv), full((16, 16))).err();
    assert!(
        matches!(
            copied,
            Some(GpuError::Contract(ContractError::MissingUsage {
                needed: "copy_src"
            }))
        ),
        "{copied:?}"
    );
    wait(&s.submit().expect("an empty submission"));
    drop((yuv, target));
    env.finish();
}

/// Distinct codes of a `w` x `h` Y plane of `bits` bits and of its `w/2` x `h/2` CbCr plane.
fn yuv_codes((w, h): (u32, u32), bits: u32) -> (Vec<u16>, Vec<[u16; 2]>) {
    let max = (1u32 << bits) - 1;
    let y = (0..w * h)
        .map(|i| ((i * 167 + 11) % (max + 1)) as u16)
        .collect();
    let chroma = (0..(w / 2) * (h / 2))
        .map(|i| {
            let cb = (i * 97 + 3) % (max + 1);
            [cb as u16, (max - (i * 61) % (max + 1)) as u16]
        })
        .collect();
    (y, chroma)
}

/// The plane bytes of `codes` as `format` stores them: a byte per code (NV12), or a
/// little-endian word with the code in its top 10 bits (P010).
fn plane_bytes(format: Fourcc, codes: impl IntoIterator<Item = u16>) -> Vec<u8> {
    codes
        .into_iter()
        .flat_map(|c| {
            if format == Fourcc::P010 {
                (c << 6).to_le_bytes().to_vec()
            } else {
                vec![c as u8]
            }
        })
        .collect()
}

/// What a plane view samples of `code`: code / 255 (R8), or the word / 65535 (R16).
fn view_sample(format: Fourcc, code: u16) -> f32 {
    if format == Fourcc::P010 {
        f32::from(code << 6) / 65535.0
    } else {
        f32::from(code) / 255.0
    }
}

/// A YCbCr buffer the device fills with distinct codes samples, through each of its plane
/// views (`Input::Plane`), its codes texel for texel: every candidate format and modifier.
#[test]
fn yuv_planes_sample_their_filled_codes_all_candidates() {
    let env = GpuTestEnv::new("yuv_planes_sample_their_filled_codes_all_candidates");
    let device = env.device();
    let pipelines = Pipelines::new(device, ImageFormat::Rgba16Float);
    let extent = (16, 16);
    let mut failures = Vec::new();
    for format in [Fourcc::NV12, Fourcc::P010] {
        let bits = if format == Fourcc::P010 { 10 } else { 8 };
        let (y, chroma) = yuv_codes(extent, bits);
        let luma_bytes = plane_bytes(format, y.iter().copied());
        let chroma_bytes = plane_bytes(format, chroma.iter().flatten().copied());
        for (name, modifier) in yuv_candidates(device) {
            let case = format!("{format:?} {name}");
            let buffer = device
                .export_filled_ycbcr(format, modifier, extent, &[&luma_bytes, &chroma_bytes])
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            let planes = buffer.planes();
            let image = device
                .import_dmabuf(&buffer.desc(&planes), ForeignUsage::Sampled)
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            for (plane, size) in [(0, extent), (1, (extent.0 / 2, extent.1 / 2))] {
                let target = device
                    .create_image(&image_desc(
                        size,
                        ImageFormat::Rgba16Float,
                        usage(false, true, false, true),
                    ))
                    .expect("a target");
                let mut s = device.begin_submission().expect("a slot");
                {
                    let inputs = [Input::Plane(&image, plane)];
                    let mut pass = s
                        .render(
                            Target::Image(&target),
                            Load::Clear([0.0; 4]),
                            full(size),
                            &inputs,
                        )
                        .unwrap_or_else(|e| panic!("{case} plane {plane}: {e}"));
                    let push = quad(full(size), size, [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
                    pass.draw(&pipelines.texture, &push, Some((0, Filter::Nearest)))
                        .expect("the plane");
                }
                let readback = s
                    .copy_to_host(Input::Image(&target), full(size))
                    .expect("a copy");
                wait(&s.submit().expect("submit"));
                let bytes = readback.bytes().expect("complete");
                let stride = readback.stride() as usize;
                for ty in 0..size.1 {
                    for tx in 0..size.0 {
                        let at = ty as usize * stride + tx as usize * 8;
                        let got: Vec<f32> = (0..4)
                            .map(|c| {
                                half_to_f32(u16::from_le_bytes([
                                    bytes[at + 2 * c],
                                    bytes[at + 2 * c + 1],
                                ]))
                            })
                            .collect();
                        let i = (ty * size.0 + tx) as usize;
                        let want = match plane {
                            0 => [view_sample(format, y[i]), 0.0, 0.0, 1.0],
                            _ => [
                                view_sample(format, chroma[i][0]),
                                view_sample(format, chroma[i][1]),
                                0.0,
                                1.0,
                            ],
                        };
                        // FP16 holds a sample to 2^-11 near 1.
                        let off = got
                            .iter()
                            .zip(want)
                            .any(|(&g, w)| (g - w).abs() > 1.0 / 2048.0);
                        if off {
                            failures.push(format!(
                                "{case} plane {plane} ({tx}, {ty}): {got:?} != {want:?}"
                            ));
                        }
                    }
                }
                drop((readback, target));
            }
            drop(image);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(pipelines);
    env.finish();
}

/// A plane input names a plane view of a YCbCr import: an RGB import has none, a YCbCr one
/// none past its CbCr plane; a plane is not copied to the host.
#[test]
fn plane_inputs_need_a_plane_view() {
    let env = GpuTestEnv::new("plane_inputs_need_a_plane_view");
    let device = env.device();
    let rgb_buffer = env.buffers().allocate(
        16,
        16,
        Fourcc::ARGB8888,
        super::support::rgb_modifier(device),
        GbmUsage::Rendering,
    );
    let rgb_planes = rgb_buffer.planes();
    let rgb = device
        .import_dmabuf(&rgb_buffer.desc(&rgb_planes), ForeignUsage::Sampled)
        .expect("an RGB import");
    let nv12_buffer = export_dmabuf(device, Fourcc::NV12, Modifier::LINEAR, 2, (16, 16));
    let nv12_planes = nv12_buffer.planes();
    let nv12 = device
        .import_dmabuf(&nv12_buffer.desc(&nv12_planes), ForeignUsage::Sampled)
        .expect("an NV12 import");
    let target = device
        .create_image(&image_desc(
            (16, 16),
            ImageFormat::Rgba8Unorm,
            usage(false, true, false, false),
        ))
        .expect("a target");
    let mut s = device.begin_submission().expect("a slot");
    for (input, plane) in [(&rgb, 0), (&nv12, 2)] {
        let inputs = [Input::Plane(input, plane)];
        let refused = s
            .render(
                Target::Image(&target),
                Load::Discard,
                full((16, 16)),
                &inputs,
            )
            .err();
        assert!(
            matches!(
                refused,
                Some(GpuError::Contract(ContractError::ColorPlane { plane: p })) if p == plane
            ),
            "plane {plane}: {refused:?}"
        );
    }
    let copied = s.copy_to_host(Input::Plane(&nv12, 0), full((16, 16))).err();
    assert!(
        matches!(
            copied,
            Some(GpuError::Contract(ContractError::MissingUsage {
                needed: "copy_src"
            }))
        ),
        "{copied:?}"
    );
    wait(&s.submit().expect("an empty submission"));
    drop((rgb, nv12, target));
    env.finish();
}

/// The filled export takes YCbCr formats the device samples with the modifier, even nonzero
/// extents, and exactly the planes' bytes; no export reaches Vulkan with a zero side
/// (VUID-VkImageCreateInfo-extent-00944, -00945).
#[test]
fn filled_yuv_exports_refuse_what_they_cannot_fill() {
    let env = GpuTestEnv::new("filled_yuv_exports_refuse_what_they_cannot_fill");
    let device = env.device();
    let luma = [0u8; 256];
    let chroma = [0u8; 128];
    let mut refused = vec![
        (
            Fourcc::ARGB8888,
            Modifier::LINEAR,
            (16, 16),
            vec![&luma[..]],
        ),
        (
            Fourcc::NV12,
            DG2_MODIFIERS[2].1,
            (16, 16),
            vec![&luma[..], &chroma[..]],
        ),
        (
            Fourcc::NV12,
            Modifier::LINEAR,
            (15, 16),
            vec![&luma[..], &chroma[..]],
        ),
    ];
    for format in [Fourcc::NV12, Fourcc::P010] {
        for extent in [(0, 2), (2, 0), (0, 0)] {
            refused.push((format, Modifier::LINEAR, extent, vec![&[][..], &[][..]]));
        }
    }
    for (format, modifier, extent, planes) in refused {
        let got = device.export_filled_ycbcr(format, modifier, extent, &planes);
        assert!(
            matches!(got, Err(koke_gpu::ExportError::Unsupported)),
            "{format:?} {modifier:?} {extent:?}: {got:?}"
        );
    }
    let empty = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        export_dmabuf(device, Fourcc::ARGB8888, Modifier::LINEAR, 1, (0, 16))
    }));
    let message = empty.err().and_then(|e| e.downcast::<String>().ok());
    assert!(
        message
            .as_deref()
            .is_some_and(|m| m.ends_with(&koke_gpu::ExportError::Unsupported.to_string())),
        "{message:?}"
    );
    for planes in [vec![&luma[..]], vec![&luma[..], &chroma[..127]]] {
        let got = device.export_filled_ycbcr(Fourcc::NV12, Modifier::LINEAR, (16, 16), &planes);
        assert!(
            matches!(
                got,
                Err(koke_gpu::ExportError::Gpu(GpuError::Contract(
                    ContractError::OutOfBounds { .. }
                )))
            ),
            "{got:?}"
        );
    }
    env.finish();
}

/// The block pattern of the RGB10 test: 2 x 2 blocks of distinct 10-bit codes.
fn rgb10_codes(x: u32, y: u32) -> [u32; 4] {
    let (bx, by) = (x / 2, y / 2);
    let red = (by * 8 + bx) * 1023 / 63;
    [red, 1023 - red, (red * 7 + 3) % 1024, (bx + by) % 4]
}

/// D0's L3: a client's RGB10 buffer, written as another client would (through a render
/// target import) and imported as a client buffer is, samples to its codes within one
/// (10-bit) code, every tested format and modifier; an X format samples as opaque.
#[test]
fn rgb10_client_buffers_sample_their_codes_all_modifiers() {
    let env = GpuTestEnv::new("rgb10_client_buffers_sample_their_codes_all_modifiers");
    let device = env.device();
    let size = (16, 16);
    let pipelines = Pipelines::new(device, ImageFormat::Rgba16Float);
    let mut failures = Vec::new();
    for format in RGB10 {
        let opaque = koke_gpu::FormatTable::is_opaque(format);
        for (name, modifier, _) in rgb_modifiers(env.device()) {
            let case = format!("{format:?} {name}");
            let storage = super::support::storage_format(device, format);
            let buffer =
                env.buffers()
                    .allocate(size.0, size.1, storage, modifier, GbmUsage::Rendering);
            let planes = buffer.planes();
            let mut desc = buffer.desc(&planes);
            desc.format = format;
            let writer = device
                .import_dmabuf(&desc, ForeignUsage::RenderTarget)
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            let mut s = device.begin_submission().expect("a slot");
            for y in (0..size.1).step_by(2) {
                for x in (0..size.0).step_by(2) {
                    let [r, g, b, a] = rgb10_codes(x, y);
                    let clear = [r, g, b].map(|c| c as f32 / 1023.0);
                    let block = PxRect {
                        x: x as i32,
                        y: y as i32,
                        width: 2,
                        height: 2,
                    };
                    let color = Load::Clear([clear[0], clear[1], clear[2], a as f32 / 3.0]);
                    drop(
                        s.render(Target::Foreign(&writer), color, block, &[])
                            .expect("a clear"),
                    );
                }
            }
            s.submit().expect("the client's frame");
            let texture = device
                .import_dmabuf(&desc, ForeignUsage::Sampled)
                .unwrap_or_else(|e| panic!("{case}: {e}"));
            let image = device
                .create_image(&image_desc(
                    size,
                    ImageFormat::Rgba16Float,
                    usage(false, true, false, true),
                ))
                .expect("an image");
            let mut s = device.begin_submission().expect("a slot");
            {
                let inputs = [Input::Foreign(&texture)];
                let mut pass = s
                    .render(
                        Target::Image(&image),
                        Load::Clear([0.0; 4]),
                        full(size),
                        &inputs,
                    )
                    .expect("a pass");
                let push = quad(full(size), size, [0.0, 0.0, 1.0, 1.0], [1.0; 4]);
                pass.draw(&pipelines.texture, &push, Some((0, Filter::Nearest)))
                    .expect("the texture");
            }
            let readback = s
                .copy_to_host(Input::Image(&image), full(size))
                .expect("a copy");
            wait(&s.submit().expect("submit"));
            let bytes = readback.bytes().expect("complete");
            let stride = readback.stride() as usize;
            for y in 0..size.1 {
                for x in 0..size.0 {
                    let at = y as usize * stride + x as usize * 8;
                    let got: Vec<f32> = (0..4)
                        .map(|c| {
                            half_to_f32(u16::from_le_bytes([
                                bytes[at + 2 * c],
                                bytes[at + 2 * c + 1],
                            ]))
                        })
                        .collect();
                    let [r, g, b, a] = rgb10_codes(x, y);
                    let alpha = if opaque { 1.0 } else { a as f32 / 3.0 };
                    let want = [
                        r as f32 / 1023.0,
                        g as f32 / 1023.0,
                        b as f32 / 1023.0,
                        alpha,
                    ];
                    // FP16 holds a 10-bit code to a quarter code; one code is the tolerance.
                    let off = got
                        .iter()
                        .zip(want)
                        .any(|(&g, w)| ((g - w) * 1023.0).abs() > 1.0);
                    if off {
                        failures.push(format!("{case} ({x}, {y}): {got:?} != {want:?}"));
                    }
                }
            }
            drop((readback, image, texture, writer));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    drop(pipelines);
    env.finish();
}

/// The start-up check (ADR-029 decision 30) supports RGB10 on every tested RGB modifier and the YUV
/// candidates as far as their imports; a modifier the table lacks and a format koke-gpu does
/// not import are unsupported; the check leaves nothing behind.
#[test]
fn client_format_check_supports_rgb10_and_the_yuv_candidates() {
    let mut env = GpuTestEnv::new("client_format_check_supports_rgb10_and_the_yuv_candidates");
    // The device keeps its latest fence: a first submission before the baseline.
    wait(
        &env.device()
            .begin_submission()
            .expect("a slot")
            .submit()
            .expect("an empty submission"),
    );
    let baseline = env.baseline();
    let rgb = rgb_modifiers(env.device());
    let mut candidates: Vec<(Fourcc, Modifier)> = RGB10
        .iter()
        .flat_map(|&f| rgb.iter().map(move |&(_, m, _)| (f, m)))
        .collect();
    let rgb_count = candidates.len();
    for format in [Fourcc::NV12, Fourcc::P010] {
        candidates.extend(
            yuv_modifiers(env.device())
                .into_iter()
                .map(|(_, m)| (format, m)),
        );
    }
    let unknown = Modifier(0x0100_0000_0000_0099);
    candidates.push((Fourcc::ARGB2101010, unknown));
    candidates.push((Fourcc(u32::from_le_bytes(*b"NV16")), Modifier::LINEAR));
    let table = env
        .device()
        .check_client_formats(&candidates, std::time::Duration::from_secs(2));
    eprintln!("{:#?}", table.entries());
    assert_eq!(table.entries().len(), candidates.len());
    for &(format, modifier) in &candidates[..candidates.len() - 2] {
        assert_eq!(
            table.outcome(format, modifier),
            Some(CheckOutcome::Supported),
            "{format:?} {modifier:?}"
        );
    }
    assert_eq!(
        table.outcome(Fourcc::ARGB2101010, unknown),
        Some(CheckOutcome::Unsupported)
    );
    let nv16 = table.entries().last().expect("the last candidate");
    assert_eq!((nv16.0.path, nv16.1), (None, CheckOutcome::Unsupported));
    let paths: Vec<_> = table.entries().iter().map(|(f, _)| f.path).collect();
    assert!(
        paths[..rgb_count]
            .iter()
            .all(|p| *p == Some(SamplePath::Rgb))
    );
    env.assert_back_to(&baseline);
    env.finish();
}

/// A check whose GPU work cannot finish in its deadline says `Timeout`, not unsupported.
#[test]
fn client_format_check_without_time_times_out() {
    let env = GpuTestEnv::new("client_format_check_without_time_times_out");
    let pipelines = Pipelines::new(env.device(), ImageFormat::Rgba8Unorm);
    let heavy = super::support::Heavy::new(env.device());
    let busy = heavy.submit(env.device(), &pipelines);
    let modifier = super::support::rgb_modifier(env.device());
    let table = env.device().check_client_formats(
        &[(Fourcc::ARGB2101010, modifier)],
        std::time::Duration::ZERO,
    );
    assert_eq!(
        table.outcome(Fourcc::ARGB2101010, modifier),
        Some(CheckOutcome::Timeout)
    );
    wait(&busy);
    drop((heavy, pipelines));
    env.finish();
}

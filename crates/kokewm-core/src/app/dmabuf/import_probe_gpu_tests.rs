// SPDX-License-Identifier: GPL-3.0-or-later
//! Probes of the clients' dmabuf import check on the render node (L3, feature `gpu-tests`;
//! dog3, the create_immed protocol error of a client's buffer): the renderer's import check
//! run exactly as the deferred dispatch runs it ([`DmabufImporter::import`] of a Smithay
//! `Dmabuf` whose planes are separate fds, as `create_immed` delivers them), over the
//! advertised matrix (E1), the plane layouts of video and browser clients (E2) and the
//! imports held alive at once (E3): exploratory, `#[ignore]`d, run by name, each case
//! printing one `PROBE|` line. Two stay as regression tests: the classification of failures
//! (E4) and a client that closes its fds right after `create_immed`.

use std::cell::RefCell;
use std::fs::File;
use std::num::NonZeroU32;
use std::os::fd::{AsFd, OwnedFd};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;

use koke_gpu::testing::{FENCE_WAIT, GpuTestEnv, LossStage, inject_loss_at};
use koke_gpu::{DeviceEpoch, DeviceOptions, GpuDevice, Validation};
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Format, Fourcc, Modifier};
use smithay::reexports::gbm;

use crate::app::deferred::{DmabufImporter, ImportFailed};
use crate::drm_modifiers::{
    I915_4_TILED, I915_4_TILED_DG2_MC_CCS, I915_4_TILED_DG2_RC_CCS, I915_4_TILED_DG2_RC_CCS_CC,
};
use crate::testkit::client::{DmabufCreate, DmabufSpec, DmabufSpecPlane};
use crate::testkit::gpu_fixture::GpuFixture;
use crate::vk_smithay::{ModifierPolicy, VkRenderer};

/// Every fourcc whose pairs the probes look for in the device's tables.
const FOURCCS: [Fourcc; 17] = [
    Fourcc::Argb8888,
    Fourcc::Xrgb8888,
    Fourcc::Abgr8888,
    Fourcc::Xbgr8888,
    Fourcc::Argb2101010,
    Fourcc::Xrgb2101010,
    Fourcc::Abgr2101010,
    Fourcc::Xbgr2101010,
    Fourcc::Abgr16161616f,
    Fourcc::Xbgr16161616f,
    Fourcc::Nv12,
    Fourcc::P010,
    Fourcc::Yuv420,
    Fourcc::Nv21,
    Fourcc::P012,
    Fourcc::P016,
    Fourcc::Rgb565,
];

const RGB8: [Fourcc; 4] = [
    Fourcc::Argb8888,
    Fourcc::Xrgb8888,
    Fourcc::Abgr8888,
    Fourcc::Xbgr8888,
];

const SIZES: [(u32, u32); 6] = [
    (1, 1),
    (64, 48),
    (1023, 767),
    (1920, 1080),
    (2880, 1620),
    (3840, 2160),
];

fn render_node() -> PathBuf {
    std::env::var_os("KOKE_GPU_NODE").map_or_else(|| "/dev/dri/renderD128".into(), PathBuf::from)
}

fn gbm_device() -> gbm::Device<File> {
    let file = File::options()
        .read(true)
        .write(true)
        .open(render_node())
        .expect("the render node");
    gbm::Device::new(file).expect("GBM on the render node")
}

fn mod_name(m: Modifier) -> String {
    let raw = u64::from(m);
    let name = match m {
        Modifier::Linear => "LINEAR",
        Modifier::I915_x_tiled => "X_TILED",
        Modifier::I915_y_tiled => "Y_TILED",
        Modifier::Invalid => "INVALID",
        m if m == I915_4_TILED => "4_TILED",
        m if m == I915_4_TILED_DG2_RC_CCS => "4_TILED_DG2_RC_CCS",
        m if m == I915_4_TILED_DG2_RC_CCS_CC => "4_TILED_DG2_RC_CCS_CC",
        m if m == I915_4_TILED_DG2_MC_CCS => "4_TILED_DG2_MC_CCS",
        _ => "?",
    };
    format!("{name}({raw:#x})")
}

fn is_yuv(f: Fourcc) -> bool {
    matches!(
        f,
        Fourcc::Nv12 | Fourcc::P010 | Fourcc::Yuv420 | Fourcc::Nv21 | Fourcc::P012 | Fourcc::P016
    )
}

/// A buffer object as a client holds it: its dmabuf fd, its memory planes (offset, stride)
/// and its size, and what made it.
struct ClientBo {
    fd: OwnedFd,
    planes: Vec<(u32, u32)>,
    size: u64,
    producer: &'static str,
}

fn bo_size(fd: &OwnedFd) -> u64 {
    rustix::fs::seek(fd, rustix::fs::SeekFrom::End(0)).expect("a dma-buf's size")
}

/// A GBM buffer object with exactly `modifier`, as a browser allocates (`scanout`: with
/// `GBM_BO_USE_SCANOUT`, which `gbm_bo_create_with_modifiers` implies).
fn gbm_bo(
    gbm: &gbm::Device<File>,
    (w, h): (u32, u32),
    fourcc: Fourcc,
    modifier: Modifier,
    scanout: bool,
) -> Result<ClientBo, String> {
    let flags = if scanout {
        gbm::BufferObjectFlags::SCANOUT | gbm::BufferObjectFlags::RENDERING
    } else {
        gbm::BufferObjectFlags::RENDERING
    };
    let bo = gbm
        .create_buffer_object_with_modifiers2::<()>(w, h, fourcc, std::iter::once(modifier), flags)
        .map_err(|e| format!("gbm alloc: {e}"))?;
    if bo.modifier() != modifier {
        return Err(format!("gbm chose {}", mod_name(bo.modifier())));
    }
    let fd = bo.fd().map_err(|e| format!("gbm fd: {e}"))?;
    let planes = (0..bo.plane_count() as i32)
        .map(|p| (bo.offset(p), bo.stride_for_plane(p)))
        .collect();
    let size = bo_size(&fd);
    Ok(ClientBo {
        fd,
        planes,
        size,
        producer: if scanout { "gbm-scanout" } else { "gbm" },
    })
}

/// A dmabuf the device allocates and exports itself with exactly `modifier` and `planes`
/// memory planes (the producer when GBM cannot allocate the pair).
fn vk_bo(
    gpu: &GpuDevice,
    extent: (u32, u32),
    fourcc: Fourcc,
    modifier: Modifier,
    planes: u32,
) -> Result<ClientBo, String> {
    // Y and CbCr are memory planes of their own.
    let planes = if is_yuv(fourcc) {
        planes.max(2)
    } else {
        planes
    };
    let exported = catch_unwind(AssertUnwindSafe(|| {
        crate::vk_smithay::testing::export_planes(gpu, fourcc, modifier, planes, extent)
    }))
    .map_err(|p| {
        p.downcast_ref::<String>()
            .cloned()
            .unwrap_or_else(|| "vk export panicked".into())
    })?;
    let layout = exported
        .planes()
        .iter()
        .map(|p| (p.offset, p.stride))
        .collect();
    Ok(ClientBo {
        fd: exported.fd().try_clone_to_owned().expect("dup"),
        planes: layout,
        size: exported.size(),
        producer: "vk-export",
    })
}

/// The `Dmabuf` Smithay makes of a `create_immed` of `extent`, `fourcc` and `modifier` whose
/// planes are `planes` (fd, offset, stride): each plane its own fd, as received.
fn smithay_dmabuf(
    extent: (u32, u32),
    fourcc: Fourcc,
    modifier: Modifier,
    planes: &[(&OwnedFd, u32, u32)],
) -> Dmabuf {
    let mut b = Dmabuf::builder(
        (extent.0 as i32, extent.1 as i32),
        fourcc,
        modifier,
        DmabufFlags::empty(),
    );
    for &(fd, offset, stride) in planes {
        b.add_plane(fd.try_clone().expect("dup a plane fd"), offset, stride);
    }
    b.build().expect("planes")
}

/// What Smithay's `create_dmabuf` would refuse before the import check (other protocol
/// errors than the one probed): `None` if it passes.
fn smithay_refusal(height: u32, planes: &[(u64, u32, u32)]) -> Option<String> {
    for (i, &(size, offset, stride)) in planes.iter().enumerate() {
        let end = u64::from(stride) * u64::from(height) + u64::from(offset);
        if u64::from(offset) > size || u64::from(offset) + u64::from(stride) > size {
            return Some(format!("smithay out_of_bounds plane {i}"));
        }
        if i == 0 && end > size {
            return Some("smithay out_of_bounds plane 0 rows".into());
        }
    }
    None
}

/// The import check of `d`, as the deferred dispatch runs it.
fn check(vk: &RefCell<VkRenderer>, d: &Dmabuf) -> Result<(), ImportFailed> {
    DmabufImporter::import(&mut *vk.borrow_mut(), d)
}

fn outcome(r: &Result<(), ImportFailed>) -> String {
    match r {
        Ok(()) => "PASS".into(),
        Err(ImportFailed::DeviceLost) => "FAIL|DeviceLost".into(),
        Err(ImportFailed::Rejected(r)) => {
            format!(
                "FAIL|Rejected {:?} {}: {}",
                r.fault,
                r.kind.as_str(),
                r.error
            )
        }
    }
}

/// The pairs of `fourcc` in the device's sample table: (modifier, memory planes, extent).
fn sample_pairs(vk: &VkRenderer, fourcc: Fourcc) -> Vec<(Modifier, u32, (u32, u32))> {
    crate::vk_smithay::testing::table_pairs(vk.gpu(), fourcc, false)
}

fn render_pairs(vk: &VkRenderer, fourcc: Fourcc) -> Vec<(Modifier, u32)> {
    crate::vk_smithay::testing::table_pairs(vk.gpu(), fourcc, true)
        .into_iter()
        .map(|(modifier, planes, _)| (modifier, planes))
        .collect()
}

/// E1 one case: `bo` made for `alloc`, imported as `extent` with its own planes.
fn import_bo(
    vk: &RefCell<VkRenderer>,
    bo: &ClientBo,
    extent: (u32, u32),
    fourcc: Fourcc,
    modifier: Modifier,
) -> String {
    let planes: Vec<_> = bo.planes.iter().map(|&(o, s)| (&bo.fd, o, s)).collect();
    let sized: Vec<_> = bo.planes.iter().map(|&(o, s)| (bo.size, o, s)).collect();
    if let Some(refusal) = smithay_refusal(extent.1, &sized) {
        return format!("SMITHAY|{refusal}");
    }
    let d = smithay_dmabuf(extent, fourcc, modifier, &planes);
    outcome(&check(vk, &d))
}

fn layout(bo: &ClientBo) -> String {
    let planes: Vec<String> = bo.planes.iter().map(|(o, s)| format!("{o}/{s}")).collect();
    format!(
        "planes={} [{}] size={}",
        bo.planes.len(),
        planes.join(" "),
        bo.size
    )
}

/// Drops the cache entries of gone buffers and lets the device destroy their imports.
fn settle(gpu: &mut GpuFixture) {
    gpu.renderer().borrow_mut().sweep_caches();
    gpu.settle();
}

/// E1: every pair the renderer advertises (and so every pair a scanout tranche could carry:
/// render set ∩ RGB8 ∖ INVALID), allocated with exactly that modifier at each size, by GBM
/// (as a client allocates, with and without scan-out) or else by the device, then checked;
/// and the pairs of the device's own tables that are not advertised, and the implicit
/// modifier, which Smithay passes to the check as well (it checks the fourcc only).
#[test]
#[ignore = "exploratory probe (dog3 E1), run by name"]
fn probe_e1_advertised_matrix() {
    let mut gpu = GpuFixture::with_checked_client_formats("probe_e1_advertised_matrix");
    let vk = gpu.renderer();
    let advertised = vk.borrow().dmabuf_formats();
    let gbm = gbm_device();
    for fourcc in FOURCCS {
        let sample = sample_pairs(&vk.borrow(), fourcc);
        let render = render_pairs(&vk.borrow(), fourcc);
        for (m, planes, extent) in &sample {
            let adv = advertised.contains(&Format {
                code: fourcc,
                modifier: *m,
            });
            println!(
                "PROBE|E1-table|{fourcc:?}|{}|sample planes={planes} max={extent:?}|advertised={adv}",
                mod_name(*m)
            );
        }
        for (m, planes) in &render {
            println!(
                "PROBE|E1-table|{fourcc:?}|{}|render planes={planes}",
                mod_name(*m)
            );
        }
        if sample.is_empty() && render.is_empty() {
            println!("PROBE|E1-table|{fourcc:?}|-|not in the device's tables");
        }
    }
    let mut pairs: Vec<Format> = advertised.iter().copied().collect();
    pairs.sort_by_key(|f| (f.code as u32, u64::from(f.modifier)));
    println!("PROBE|E1-set|advertised pairs={}", pairs.len());
    for f in &pairs {
        let scanout = RGB8.contains(&f.code) && f.modifier != Modifier::Invalid;
        println!(
            "PROBE|E1-set|{:?}|{}|scanout-tranche-candidate={scanout}",
            f.code,
            mod_name(f.modifier)
        );
    }

    for f in &pairs {
        let planes = sample_pairs(&vk.borrow(), f.code)
            .iter()
            .find(|(m, _, _)| *m == f.modifier)
            .map_or(1, |(_, p, _)| *p);
        for size in SIZES {
            // A 4:2:0 buffer of odd extent is a crop of an even allocation.
            let alloc = if is_yuv(f.code) {
                (size.0.next_multiple_of(2), size.1.next_multiple_of(2))
            } else {
                size
            };
            let mut gbm_made = false;
            for scanout in [false, true] {
                match gbm_bo(&gbm, alloc, f.code, f.modifier, scanout) {
                    Ok(bo) => {
                        gbm_made = true;
                        let r = import_bo(&vk, &bo, size, f.code, f.modifier);
                        println!(
                            "PROBE|E1|{:?}|{}|{}x{}|{}|{}|{r}",
                            f.code,
                            mod_name(f.modifier),
                            size.0,
                            size.1,
                            bo.producer,
                            layout(&bo)
                        );
                    }
                    Err(e) => println!(
                        "PROBE|E1|{:?}|{}|{}x{}|gbm{}|NOALLOC|{e}",
                        f.code,
                        mod_name(f.modifier),
                        size.0,
                        size.1,
                        if scanout { "-scanout" } else { "" }
                    ),
                }
            }
            if !gbm_made || is_yuv(f.code) {
                let made = vk_bo(vk.borrow().gpu(), alloc, f.code, f.modifier, planes);
                match made {
                    Ok(bo) => {
                        let r = import_bo(&vk, &bo, size, f.code, f.modifier);
                        println!(
                            "PROBE|E1|{:?}|{}|{}x{}|{}|{}|{r}",
                            f.code,
                            mod_name(f.modifier),
                            size.0,
                            size.1,
                            bo.producer,
                            layout(&bo)
                        );
                    }
                    Err(e) => println!(
                        "PROBE|E1|{:?}|{}|{}x{}|vk-export|NOALLOC|{e}",
                        f.code,
                        mod_name(f.modifier),
                        size.0,
                        size.1
                    ),
                }
            }
            settle(&mut gpu);
        }
    }

    // Pairs a client may send although they are not advertised: the device's other sample
    // modifiers (MC_CCS among them, if the device lists it), the implicit modifier, and
    // MC_CCS whatever the tables say.
    for fourcc in FOURCCS {
        if !pairs.iter().any(|f| f.code == fourcc) {
            continue;
        }
        let mut extra: Vec<(Modifier, u32)> = sample_pairs(&vk.borrow(), fourcc)
            .into_iter()
            .filter(|(m, _, _)| {
                !advertised.contains(&Format {
                    code: fourcc,
                    modifier: *m,
                })
            })
            .map(|(m, p, _)| (m, p))
            .collect();
        for m in [Modifier::Invalid, I915_4_TILED_DG2_MC_CCS] {
            if !extra.iter().any(|(e, _)| *e == m) {
                extra.push((m, 1));
            }
        }
        for (m, planes) in extra {
            let size = (1920, 1080);
            let bo = if m == Modifier::Invalid {
                // An implicit-modifier buffer: GBM's own choice without a modifier list.
                gbm.create_buffer_object::<()>(
                    size.0,
                    size.1,
                    fourcc,
                    gbm::BufferObjectFlags::RENDERING,
                )
                .map_err(|e| format!("gbm alloc: {e}"))
                .and_then(|bo| {
                    let fd = bo.fd().map_err(|e| format!("gbm fd: {e}"))?;
                    let planes = (0..bo.plane_count() as i32)
                        .map(|p| (bo.offset(p), bo.stride_for_plane(p)))
                        .collect();
                    let size = bo_size(&fd);
                    Ok(ClientBo {
                        fd,
                        planes,
                        size,
                        producer: "gbm-implicit",
                    })
                })
            } else {
                gbm_bo(&gbm, size, fourcc, m, true)
                    .or_else(|_| vk_bo(vk.borrow().gpu(), size, fourcc, m, planes))
            };
            match bo {
                Ok(bo) => {
                    let r = import_bo(&vk, &bo, size, fourcc, m);
                    println!(
                        "PROBE|E1-unadvertised|{fourcc:?}|{}|1920x1080|{}|{}|{r}",
                        mod_name(m),
                        bo.producer,
                        layout(&bo)
                    );
                }
                Err(e) => println!(
                    "PROBE|E1-unadvertised|{fourcc:?}|{}|1920x1080|-|NOALLOC|{e}",
                    mod_name(m)
                ),
            }
            settle(&mut gpu);
        }
    }
    drop(vk);
    gpu.finish();
}

/// A carrier BO of at least `bytes` (GBM XRGB8888, 16 KiB rows): memory a layout
/// probe describes as it likes.
fn carrier(gbm: &gbm::Device<File>, bytes: u64) -> ClientBo {
    let rows = u32::try_from(bytes.div_ceil(16384) + 1).expect("a small carrier");
    gbm_bo(gbm, (4096, rows), Fourcc::Xrgb8888, Modifier::Linear, false)
        .or_else(|_| {
            let bo = gbm
                .create_buffer_object::<()>(
                    4096,
                    rows,
                    Fourcc::Xrgb8888,
                    gbm::BufferObjectFlags::RENDERING,
                )
                .map_err(|e| format!("gbm alloc: {e}"))?;
            let fd = bo.fd().map_err(|e| format!("gbm fd: {e}"))?;
            let planes = (0..bo.plane_count() as i32)
                .map(|p| (bo.offset(p), bo.stride_for_plane(p)))
                .collect();
            let size = bo_size(&fd);
            Ok::<_, String>(ClientBo {
                fd,
                planes,
                size,
                producer: "gbm",
            })
        })
        .expect("a carrier")
}

/// Who refused an import: kokeWM's own rules (koke-gpu's checks before Vulkan) or the driver
/// (a Vulkan call).
fn refused_by(result: &str) -> &'static str {
    if result == "PASS" {
        ""
    } else if result.contains("odd extent") {
        "|by=kokeWM extent rule (koke-gpu check_extent)"
    } else if result.contains("Vulkan") || result.contains("vk") || result.contains("out of") {
        "|by=driver"
    } else {
        "|by=kokeWM check"
    }
}

/// E2 one case: `fourcc`/`modifier` of `extent` with `planes` (index of the BO in `bos`,
/// offset, stride).
fn layout_case(
    vk: &RefCell<VkRenderer>,
    name: &str,
    extent: (u32, u32),
    fourcc: Fourcc,
    modifier: Modifier,
    bos: &[&ClientBo],
    planes: &[(usize, u32, u32)],
) {
    let sized: Vec<_> = planes
        .iter()
        .map(|&(b, o, s)| (bos[b].size, o, s))
        .collect();
    let desc: Vec<String> = planes
        .iter()
        .map(|(b, o, s)| format!("bo{b}:{o}/{s}"))
        .collect();
    let odd = if extent.0 % 2 == 1 || extent.1 % 2 == 1 {
        "odd"
    } else {
        "even"
    };
    let what = format!(
        "{fourcc:?}|{}|{}x{}|{odd}|{name}|[{}]",
        mod_name(modifier),
        extent.0,
        extent.1,
        desc.join(" ")
    );
    if let Some(refusal) = smithay_refusal(extent.1, &sized) {
        println!("PROBE|E2|{what}|SMITHAY|{refusal}");
        return;
    }
    let fds: Vec<_> = planes.iter().map(|&(b, o, s)| (&bos[b].fd, o, s)).collect();
    let d = smithay_dmabuf(extent, fourcc, modifier, &fds);
    let r = outcome(&check(vk, &d));
    println!("PROBE|E2|{what}|{r}{}", refused_by(&r));
}

/// The rows a plane of `rows` takes with `modifier`'s tiles.
fn tile_rows(modifier: Modifier, rows: u32) -> u32 {
    match modifier {
        Modifier::Linear => rows,
        Modifier::I915_x_tiled => rows.next_multiple_of(8),
        _ => rows.next_multiple_of(32),
    }
}

/// The pitch alignment of `modifier` (the tile's width in bytes; four tiles for the CCS ones).
fn pitch_align(modifier: Modifier) -> u32 {
    match modifier {
        Modifier::Linear => 1,
        Modifier::I915_x_tiled => 512,
        m if m == I915_4_TILED => 128,
        _ => 512,
    }
}

/// WebRTC-like extents: simulcast layers, adaptive scaling steps, odd crops.
const E2_ODD: [(u32, u32); 10] = [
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
const E2_EVEN: [(u32, u32); 5] = [(320, 180), (640, 360), (1280, 720), (480, 270), (2, 2)];

/// E2: the plane layouts of video decoders and browsers. Every advertised YCbCr pair at
/// WebRTC-like odd and even extents, with chroma planes of (w+1)/2 x (h+1)/2: both planes in
/// one BO as separate fds (as Smithay delivers them), in separate BOs, with a plane-0 offset,
/// with the minimum stride (mostly not a multiple of 64) and with strides aligned to 64 and
/// 256 bytes; the device's own export (as VA-API's surfaces) of the even extent described as
/// the odd crop; the 3-plane YUV420. Then the RGB formats (8- and 10-bit) LINEAR, X_TILED and
/// 4_TILED with strides aligned to 64, 256 and 512 bytes.
#[test]
#[ignore = "exploratory probe (dog3 E2), run by name"]
fn probe_e2_plane_layouts() {
    let mut gpu = GpuFixture::with_checked_client_formats("probe_e2_plane_layouts");
    let vk = gpu.renderer();
    let advertised = vk.borrow().dmabuf_formats();
    let gbm = gbm_device();
    let yuv: Vec<Format> = advertised
        .iter()
        .filter(|f| is_yuv(f.code))
        .copied()
        .collect();
    println!(
        "PROBE|E2-set|yuv pairs advertised: {}",
        yuv.iter()
            .map(|f| format!("{:?}/{}", f.code, mod_name(f.modifier)))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for f in [
        Fourcc::Yuv420,
        Fourcc::Yvu420,
        Fourcc::Nv21,
        Fourcc::Nv16,
        Fourcc::P012,
        Fourcc::P016,
    ] {
        if !advertised.iter().any(|a| a.code == f) {
            println!(
                "PROBE|E2-set|{f:?} not advertised (Smithay answers create_immed with invalid_format before any import check)"
            );
        }
    }

    let carrier_bo = carrier(&gbm, 48 << 20);
    let other = carrier(&gbm, 16 << 20);
    for f in &yuv {
        let (fourcc, modifier) = (f.code, f.modifier);
        let bpc = if fourcc == Fourcc::Nv12 { 1 } else { 2 };
        let align = pitch_align(modifier);
        for (w, h) in E2_ODD.into_iter().chain(E2_EVEN) {
            let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
            let even = (w.next_multiple_of(2), h.next_multiple_of(2));
            // As the device exports the even extent (VA-API's surfaces are this shape),
            // described as the picture's extent.
            let made = vk_bo(vk.borrow().gpu(), even, fourcc, modifier, 1);
            match made {
                Ok(bo) => {
                    let planes: Vec<_> = bo.planes.iter().map(|&(o, s)| (0, o, s)).collect();
                    layout_case(
                        &vk,
                        &format!("device export of {}x{} ({})", even.0, even.1, layout(&bo)),
                        (w, h),
                        fourcc,
                        modifier,
                        &[&bo],
                        &planes,
                    );
                }
                Err(e) => println!(
                    "PROBE|E2|{fourcc:?}|{}|{w}x{h}|export|NOALLOC|{e}",
                    mod_name(modifier)
                ),
            }
            // A client's own layouts on carrier BOs.
            let min_y = (w * bpc).next_multiple_of(align);
            let min_uv = (cw * 2 * bpc).next_multiple_of(align);
            let strides = [
                ("min stride", min_y, min_uv),
                (
                    "strides 64-aligned",
                    (w * bpc).next_multiple_of(64).next_multiple_of(align),
                    (cw * 2 * bpc).next_multiple_of(64).next_multiple_of(align),
                ),
                (
                    "strides 256-aligned",
                    (w * bpc).next_multiple_of(256).next_multiple_of(align),
                    (cw * 2 * bpc).next_multiple_of(256).next_multiple_of(align),
                ),
                (
                    "one stride for both (Y's, as VA-API)",
                    min_y.max(min_uv),
                    min_y.max(min_uv),
                ),
            ];
            for (name, ys, uvs) in strides {
                for offset0 in [0u32, 4096] {
                    let uv = offset0 + ys * tile_rows(modifier, h);
                    layout_case(
                        &vk,
                        &format!("one BO, separate fds, {name}, plane-0 offset {offset0}"),
                        (w, h),
                        fourcc,
                        modifier,
                        &[&carrier_bo],
                        &[(0, offset0, ys), (0, uv, uvs)],
                    );
                }
            }
            // The CbCr plane after the Y plane's even-rounded rows (16-aligned as decoders do).
            let uv16 = min_y * tile_rows(modifier, h.next_multiple_of(16));
            layout_case(
                &vk,
                "one BO, CbCr after 16-aligned Y rows",
                (w, h),
                fourcc,
                modifier,
                &[&carrier_bo],
                &[(0, 0, min_y), (0, uv16, min_uv)],
            );
            layout_case(
                &vk,
                "planes in separate BOs (one per plane)",
                (w, h),
                fourcc,
                modifier,
                &[&carrier_bo, &other],
                &[(0, 0, min_y), (1, 0, min_uv)],
            );
            let _ = ch;
        }
        settle(&mut gpu);
    }
    // The 3-plane YUV420 as a client would describe it (not advertised: the import check's
    // answer, had Smithay let it through).
    for (w, h) in [(853u32, 480u32), (640, 360)] {
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        layout_case(
            &vk,
            "3 planes, one BO (not advertised)",
            (w, h),
            Fourcc::Yuv420,
            Modifier::Linear,
            &[&carrier_bo],
            &[(0, 0, w), (0, w * h, cw), (0, w * h + cw * ch, cw)],
        );
    }
    settle(&mut gpu);

    // RGB: as GBM allocates them, and on a carrier with wider strides.
    let rgb = [
        Fourcc::Argb8888,
        Fourcc::Xrgb8888,
        Fourcc::Abgr8888,
        Fourcc::Xbgr8888,
        Fourcc::Argb2101010,
        Fourcc::Xrgb2101010,
        Fourcc::Abgr2101010,
        Fourcc::Xbgr2101010,
    ];
    for fourcc in rgb {
        for modifier in [Modifier::Linear, Modifier::I915_x_tiled, I915_4_TILED] {
            if !advertised.contains(&Format {
                code: fourcc,
                modifier,
            }) {
                println!(
                    "PROBE|E2|{fourcc:?}|{}|-|not advertised",
                    mod_name(modifier)
                );
                continue;
            }
            for (w, h) in [
                (1300u32, 731u32),
                (1300, 732),
                (1023, 767),
                (853, 480),
                (1, 1),
            ] {
                let bytes = w * 4;
                let align = pitch_align(modifier);
                let mut strides = vec![
                    ("min", bytes.next_multiple_of(align)),
                    (
                        "64-aligned",
                        bytes.next_multiple_of(64).next_multiple_of(align),
                    ),
                    (
                        "256-aligned",
                        bytes.next_multiple_of(256).next_multiple_of(align),
                    ),
                    (
                        "512-aligned",
                        bytes.next_multiple_of(512).next_multiple_of(align),
                    ),
                ];
                strides.dedup_by_key(|(_, s)| *s);
                for (name, stride) in strides {
                    layout_case(
                        &vk,
                        &format!("stride {name}"),
                        (w, h),
                        fourcc,
                        modifier,
                        &[&carrier_bo],
                        &[(0, 0, stride)],
                    );
                }
                layout_case(
                    &vk,
                    "plane-0 offset 65536, stride 512-aligned",
                    (w, h),
                    fourcc,
                    modifier,
                    &[&carrier_bo],
                    &[(0, 65536, bytes.next_multiple_of(512))],
                );
                match gbm_bo(&gbm, (w, h), fourcc, modifier, true) {
                    Ok(bo) => {
                        let planes: Vec<_> = bo.planes.iter().map(|&(o, s)| (0, o, s)).collect();
                        layout_case(
                            &vk,
                            &format!("gbm-scanout {}", layout(&bo)),
                            (w, h),
                            fourcc,
                            modifier,
                            &[&bo],
                            &planes,
                        );
                    }
                    Err(e) => println!(
                        "PROBE|E2|{fourcc:?}|{}|{w}x{h}|gbm-scanout|NOALLOC|{e}",
                        mod_name(modifier)
                    ),
                }
            }
            settle(&mut gpu);
        }
    }
    drop((carrier_bo, other));
    settle(&mut gpu);
    drop(vk);
    gpu.finish();
}

fn open_fds() -> usize {
    std::fs::read_dir("/proc/self/fd").map_or(0, Iterator::count)
}

fn nofile() -> rustix::process::Rlimit {
    rustix::process::getrlimit(rustix::process::Resource::Nofile)
}

/// One small client buffer for E3: XRGB8888 LINEAR by GBM, or 2-plane NV12 4_TILED by the
/// device; only Smithay's dmabuf keeps its fds (the client's BO and fd are dropped, as they
/// live in the client's process).
fn small_dmabuf(gbm: &gbm::Device<File>, gpu: &GpuDevice, nv12: bool) -> Result<Dmabuf, String> {
    let (fourcc, modifier) = if nv12 {
        (Fourcc::Nv12, I915_4_TILED)
    } else {
        (Fourcc::Xrgb8888, Modifier::Linear)
    };
    let bo = if nv12 {
        vk_bo(gpu, (16, 16), fourcc, modifier, 1)?
    } else {
        gbm_bo(gbm, (16, 16), fourcc, modifier, false)?
    };
    let mut b = Dmabuf::builder((16, 16), fourcc, modifier, DmabufFlags::empty());
    for &(offset, stride) in &bo.planes {
        let fd = bo.fd.try_clone().map_err(|e| format!("dup: {e}"))?;
        b.add_plane(fd, offset, stride);
    }
    b.build().ok_or_else(|| "no planes".into())
}

/// E3: imports held alive at once, as surfaces hold them, never maintained (no bound, as
/// e9125f77's cache, which let entries go only with their buffers): up to 8,192 small
/// buffers, one in four a 2-plane NV12; the first failure and its error, and the fds.
fn hold_imports(gpu: &mut GpuFixture, name: &str, limit: usize) {
    let vk = gpu.renderer();
    let gbm = gbm_device();
    let start_fds = open_fds();
    println!(
        "PROBE|E3|{name}|RLIMIT_NOFILE soft={:?} hard={:?}|fds at start={start_fds}",
        nofile().current,
        nofile().maximum
    );
    let mut held: Vec<Dmabuf> = Vec::new();
    let mut failure = None;
    let mut planar = 0;
    for i in 0..limit {
        let nv12 = i % 4 == 3;
        let d = match small_dmabuf(&gbm, vk.borrow().gpu(), nv12) {
            Ok(d) => d,
            Err(e) => {
                failure = Some(format!("client side at {i} (nv12={nv12}): {e}"));
                break;
            }
        };
        let before = open_fds();
        let r = check(&vk, &d);
        let after = open_fds();
        if i < 8 {
            println!(
                "PROBE|E3|{name}|import {i} nv12={nv12}|fds held by smithay's dmabuf={}|fds added by the import={}",
                d.handles().count(),
                after as i64 - before as i64
            );
        }
        if let Err(e) = r {
            failure = Some(format!(
                "import {i} (nv12={nv12}): {}|fds={after}",
                outcome(&Err(e))
            ));
            held.push(d);
            break;
        }
        planar += usize::from(nv12);
        held.push(d);
        if (i + 1) % 1024 == 0 {
            let census = gpu.env().census().snapshot();
            println!(
                "PROBE|E3|{name}|held {}|nv12 {planar}|fds={}|census imported={} plane_views={}",
                i + 1,
                open_fds(),
                census.count(koke_gpu::census_keys::IMAGE_IMPORTED_DMABUF),
                census.count(koke_gpu::census_keys::IMAGE_PLANE_VIEWS)
            );
        }
    }
    let census = gpu.env().census().snapshot();
    println!(
        "PROBE|E3|{name}|end: held {}|first failure: {}|fds={}|census imported={} plane_views={}",
        held.len(),
        failure.as_deref().unwrap_or("none"),
        open_fds(),
        census.count(koke_gpu::census_keys::IMAGE_IMPORTED_DMABUF),
        census.count(koke_gpu::census_keys::IMAGE_PLANE_VIEWS)
    );
    drop(held);
    drop(vk);
    settle(gpu);
}

#[test]
#[ignore = "exploratory probe (dog3 E3), run by name"]
fn probe_e3_held_imports() {
    let mut gpu = GpuFixture::with_checked_client_formats("probe_e3_held_imports");
    hold_imports(&mut gpu, "unbounded, process limit", 8192);
    gpu.finish();
}

/// E3 under the soft fd limit a TTY login gets here (pam_limits: `* soft nofile 20000`):
/// where the fds run out, which step fails and with what error, and how the import check
/// classifies it.
#[test]
#[ignore = "exploratory probe (dog3 E3), run by name"]
fn probe_e3_held_imports_under_a_login_fd_limit() {
    use rustix::process::{Resource, Rlimit, setrlimit};
    let mut gpu =
        GpuFixture::with_checked_client_formats("probe_e3_held_imports_under_a_login_fd_limit");
    let was = nofile();
    setrlimit(
        Resource::Nofile,
        Rlimit {
            current: Some(20000),
            maximum: was.maximum,
        },
    )
    .expect("the soft fd limit");
    hold_imports(&mut gpu, "soft limit 20000", 8192);

    // At the limit with exactly one fd to spare: the import's own dups.
    let vk = gpu.renderer();
    let gbm = gbm_device();
    let mut spare: Vec<OwnedFd> = Vec::new();
    let d = small_dmabuf(&gbm, vk.borrow().gpu(), false).expect("a buffer");
    let mut fill = Vec::new();
    while let Ok(f) = File::open("/dev/null") {
        fill.push(f);
    }
    for free in 0..3 {
        let r = check(&vk, &d);
        println!(
            "PROBE|E3|at the fd limit with {free} fd(s) free|{}|completed={:?}",
            outcome(&r),
            vk.borrow().gpu().completed().map(|_| ())
        );
        if r.is_ok() {
            break;
        }
        vk.borrow_mut().sweep_caches();
        fill.pop();
    }
    drop(fill);
    spare.clear();
    drop(d);
    drop(vk);
    settle(&mut gpu);
    setrlimit(Resource::Nofile, was).expect("the fd limit back");
    gpu.finish();
}

/// A device of its own on the test's node, to lose (the env's stays untouched).
fn victim(env: &GpuTestEnv, epoch: DeviceEpoch) -> (GpuDevice, RefCell<VkRenderer>) {
    let device = GpuDevice::open(DeviceOptions {
        node: env.device().info().render_node,
        census: koke_resource::census::Census::default(),
        validation: Validation::CoreAndSync,
        max_in_flight: NonZeroU32::new(4).expect("4"),
        epoch,
        timeline_from: koke_resource::retire::GpuPoint::ZERO,
    })
    .expect("a device of its own");
    let mut render = koke_render::Renderer::new(&device).expect("koke-render");
    // The client formats a started kokeWM samples (NV12 and P010 among them).
    let checked = crate::app::startup_client_check(&device, &mut render, ModifierPolicy::CcsCc);
    (
        device,
        RefCell::new(VkRenderer::with_client_formats(
            render,
            ModifierPolicy::CcsCc,
            checked,
        )),
    )
}

fn end_victim(name: &str, device: GpuDevice, vk: RefCell<VkRenderer>) {
    let diagnostics = device.diagnostics();
    drop(vk);
    let lost = matches!(device.completed(), Err(koke_gpu::GpuError::DeviceLost));
    let quiesce = if lost {
        device
            .discard_deferred(FENCE_WAIT)
            .map(|q| format!("{q:?}"))
    } else {
        for _ in 0..8 {
            if device.maintain().map_or(true, |m| m.pending == 0) {
                break;
            }
        }
        Ok("not lost, settled".into())
    };
    let destroyed = device.destroy().is_ok();
    println!(
        "PROBE|E4|{name} torn down|quiesce={quiesce:?}|destroyed={destroyed}|validation errors={}",
        diagnostics.error_count()
    );
}

/// E4: the classification of the import check: a loss injected in an RGB import's memory
/// import and in an NV12 import's plane view is `DeviceLost`, and so is every failure on
/// the lost device; on a healthy device an unadvertised modifier, the implicit one and
/// planes in two BOs are unusable (not the client's fault), an odd 4:2:0 extent in an even
/// buffer passes, and none of them touches the device; after a rebuild (a new device), the
/// dmabufs that met the loss are checked again and pass, and the others are judged again
/// the same way.
#[test]
fn probe_e4_classification() {
    let env = GpuTestEnv::new("probe_e4_classification");
    let gbm = gbm_device();
    let rgb_mod = {
        let m = koke_gpu::testing::render_modifier(env.device(), koke_gpu::Fourcc::XRGB8888);
        Modifier::from(m.0)
    };
    let nv12_mod = {
        let sample = env
            .device()
            .formats()
            .sample_modifiers(koke_gpu::Fourcc::NV12);
        if sample
            .iter()
            .any(|i| Modifier::from(i.modifier.0) == I915_4_TILED)
        {
            I915_4_TILED
        } else {
            Modifier::Linear
        }
    };
    let rgb = gbm_bo(&gbm, (64, 48), Fourcc::Xrgb8888, rgb_mod, true).expect("an RGB buffer");
    let rgb_dmabuf = || {
        let planes: Vec<_> = rgb.planes.iter().map(|&(o, s)| (&rgb.fd, o, s)).collect();
        smithay_dmabuf((64, 48), Fourcc::Xrgb8888, rgb_mod, &planes)
    };
    let nv12 = vk_bo(env.device(), (64, 48), Fourcc::Nv12, nv12_mod, 1).expect("NV12");
    let nv12_dmabuf = || {
        let planes: Vec<_> = nv12.planes.iter().map(|&(o, s)| (&nv12.fd, o, s)).collect();
        smithay_dmabuf((64, 48), Fourcc::Nv12, nv12_mod, &planes)
    };
    let other = carrier(&gbm, 1 << 20);
    let rejected: Vec<(&str, Dmabuf)> = vec![
        ("unadvertised MC_CCS", {
            let planes: Vec<_> = rgb.planes.iter().map(|&(o, s)| (&rgb.fd, o, s)).collect();
            smithay_dmabuf((64, 48), Fourcc::Xrgb8888, I915_4_TILED_DG2_MC_CCS, &planes)
        }),
        ("implicit modifier", {
            let planes: Vec<_> = rgb.planes.iter().map(|&(o, s)| (&rgb.fd, o, s)).collect();
            smithay_dmabuf((64, 48), Fourcc::Xrgb8888, Modifier::Invalid, &planes)
        }),
        ("NV12 planes in two BOs", {
            let (y, uv) = (nv12.planes[0], nv12.planes[1]);
            smithay_dmabuf(
                (64, 48),
                Fourcc::Nv12,
                nv12_mod,
                &[(&nv12.fd, y.0, y.1), (&other.fd, 0, uv.1)],
            )
        }),
        ("NV12 odd extent 64x47", {
            let planes: Vec<_> = nv12.planes.iter().map(|&(o, s)| (&nv12.fd, o, s)).collect();
            smithay_dmabuf((64, 47), Fourcc::Nv12, nv12_mod, &planes)
        }),
    ];

    // What a healthy device says of each (a rebuilt one says the same).
    let healthy = [
        "FAIL|Rejected Unusable format",
        "FAIL|Rejected Unusable format",
        "FAIL|Rejected Unusable planes",
        "PASS",
    ];
    let judged = |stage: &str, vk: &RefCell<VkRenderer>| {
        for ((name, d), expected) in rejected.iter().zip(healthy) {
            let got = outcome(&check(vk, d));
            println!("PROBE|E4|{stage}|{name}|{got}");
            assert!(got.starts_with(expected), "{stage} {name}: {got}");
            assert!(vk.borrow().gpu().completed().is_ok(), "{stage} {name}");
        }
    };

    // Device A: an RGB import whose memory import meets the loss.
    let (device, vk) = victim(&env, DeviceEpoch::FIRST);
    judged("healthy device", &vk);
    assert_eq!(outcome(&check(&vk, &rgb_dmabuf())), "PASS");
    let met_loss = rgb_dmabuf();
    inject_loss_at(vk.borrow().gpu(), LossStage::ImportMemory);
    assert_eq!(outcome(&check(&vk, &met_loss)), "FAIL|DeviceLost");
    for (name, d) in &rejected[..3] {
        assert_eq!(
            outcome(&check(&vk, d)),
            "FAIL|DeviceLost",
            "lost device: {name}"
        );
    }
    end_victim("device A", device, vk);

    // Device B: an NV12 import whose second plane view meets the loss.
    let (device, vk) = victim(&env, DeviceEpoch::FIRST.next());
    let nv12_met_loss = nv12_dmabuf();
    inject_loss_at(vk.borrow().gpu(), LossStage::ImportPlaneView(0));
    assert_eq!(outcome(&check(&vk, &nv12_met_loss)), "FAIL|DeviceLost");
    end_victim("device B", device, vk);

    // Device C, the rebuild: the dmabufs that met the losses pass; the others are judged
    // again.
    let (device, vk) = victim(&env, DeviceEpoch::FIRST.next().next());
    assert_eq!(outcome(&check(&vk, &met_loss)), "PASS");
    assert_eq!(outcome(&check(&vk, &nv12_met_loss)), "PASS");
    judged("rebuilt device", &vk);
    drop((met_loss, nv12_met_loss, rejected));
    vk.borrow_mut().sweep_caches();
    end_victim("device C", device, vk);
    drop((rgb, nv12, other));
    env.finish();
}

/// E4: a client that closes its plane fds and lets go of its BO right after `create_immed`
/// (before the request even leaves its queue): the compositor holds dups, so the check
/// passes, the buffer is created and a frame shows it.
#[test]
fn a_dmabuf_whose_client_closed_its_fds_after_create_immed_passes_the_check() {
    let mut gpu =
        GpuFixture::new("a_dmabuf_whose_client_closed_its_fds_after_create_immed_passes_the_check");
    let mut client = gpu.fixture().connect().expect("a client");
    let toplevel = client.create_toplevel().expect("a toplevel");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    let gbm = gbm_device();
    let mut made = Vec::new();
    let pairs: Vec<(Fourcc, Modifier)> = [Fourcc::Xrgb8888, Fourcc::Argb8888]
        .into_iter()
        .map(|fourcc| {
            let gpu_fourcc = crate::vk_smithay::formats::fourcc_to_gpu(fourcc);
            let render = gpu.env().device().formats().render_modifiers(gpu_fourcc);
            let m = if fourcc == Fourcc::Xrgb8888
                && render
                    .iter()
                    .any(|i| i.modifier == koke_gpu::Modifier::LINEAR)
            {
                Modifier::Linear
            } else if fourcc == Fourcc::Argb8888
                && render
                    .iter()
                    .any(|i| Modifier::from(i.modifier.0) == I915_4_TILED)
            {
                I915_4_TILED
            } else {
                Modifier::from(render[0].modifier.0)
            };
            (fourcc, m)
        })
        .collect();
    for (fourcc, modifier) in pairs {
        let bo = gbm_bo(&gbm, (64, 48), fourcc, modifier, true).expect("a GBM buffer");
        let spec = DmabufSpec {
            width: 64,
            height: 48,
            fourcc: fourcc as u32,
            modifier: u64::from(modifier),
            planes: bo
                .planes
                .iter()
                .map(|&(offset, stride)| DmabufSpecPlane {
                    fd: bo.fd.as_fd().try_clone_to_owned().expect("dup"),
                    offset,
                    stride,
                })
                .collect(),
        };
        let buffer = client
            .create_dmabuf_with(spec, DmabufCreate::Immediate)
            .expect("a client dmabuf");
        client.close_dmabuf_fds(buffer);
        drop(bo);
        made.push(buffer);
    }
    gpu.fixture()
        .roundtrip(&mut client)
        .expect("no protocol error");
    let census = gpu.env().census().snapshot();
    assert_eq!(
        census.count(crate::vk_smithay::cache::DMABUF_CACHE),
        2,
        "both checks passed"
    );
    client
        .ack_configure_and_attach_buffer(toplevel, made[0])
        .expect("the first commit");
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    assert!(gpu.present(), "a frame is committed");
    gpu.release_host_buffers();
    client.destroy_toplevel(toplevel).expect("destroyed");
    for buffer in made {
        client.destroy_dmabuf(buffer).expect("destroyed");
    }
    gpu.fixture().roundtrip(&mut client).expect("a roundtrip");
    drop(client);
    gpu.fixture().settle(&mut []).expect("settled");
    gpu.settle();
    gpu.finish();
}

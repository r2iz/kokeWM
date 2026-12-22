// SPDX-License-Identifier: GPL-3.0-or-later
//! Test support that needs koke-gpu's format types, which stay inside vk_smithay: GPU tests
//! elsewhere name formats and modifiers in Smithay's types, and koke-gpu's reach them only
//! inside the images and buffers made here.

use koke_gpu::testing::SecondDevice;
#[cfg(test)]
use koke_gpu::testing::{GbmUsage, GpuTestEnv, TestBuffer};
use koke_render::reference::Image8;
#[cfg(test)]
use koke_render::reference::{Image10, RefFrame};
#[cfg(test)]
use smithay::backend::allocator::Modifier as DrmModifier;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::{Buffer as _, Fourcc as DrmFourcc};

use super::formats::{fourcc_to_gpu, with_dmabuf_desc};
#[cfg(test)]
use super::formats::{modifier_from_gpu, modifier_to_gpu};

/// The pixels of `d` as the independent device `second` reads them once the dmabuf's
/// implicit write fence has signaled: tightly packed rows of 4 bytes per pixel, in the
/// memory order of `d`'s format.
///
/// # Panics
/// If `second` cannot import or read the dmabuf.
pub(crate) fn read_back(second: &SecondDevice, d: &Dmabuf) -> Vec<u8> {
    with_dmabuf_desc(d, |desc| second.read_back(desc))
}

/// `d` as the independent device `second` reads it (see [`read_back`]): a tightly packed
/// image in `d`'s format.
///
/// # Panics
/// If `second` cannot import or read the dmabuf.
pub(crate) fn read_image(second: &SecondDevice, d: &Dmabuf) -> Image8 {
    let size = d.size();
    let width = u32::try_from(size.w).expect("a positive width");
    let height = u32::try_from(size.h).expect("a positive height");
    image_from_bytes(
        width,
        height,
        width * 4,
        d.format().code,
        read_back(second, d),
    )
}

/// `d`, of a 10-bit format, as the independent device `second` reads it (see
/// [`read_back`]): a tightly packed image in `d`'s format.
///
/// # Panics
/// If `second` cannot import or read the dmabuf.
#[cfg(test)]
pub(crate) fn read_image_10bit(second: &SecondDevice, d: &Dmabuf) -> Image10 {
    let size = d.size();
    let width = u32::try_from(size.w).expect("a positive width");
    let height = u32::try_from(size.h).expect("a positive height");
    Image10 {
        width,
        height,
        stride: width * 4,
        format: fourcc_to_gpu(d.format().code),
        bytes: read_back(second, d),
    }
}

/// The image in `bytes`: `height` rows of `stride` bytes, each starting with `width` pixels
/// in the memory order of `format`.
pub(crate) fn image_from_bytes(
    width: u32,
    height: u32,
    stride: u32,
    format: DrmFourcc,
    bytes: Vec<u8>,
) -> Image8 {
    Image8 {
        width,
        height,
        stride,
        format: fourcc_to_gpu(format),
        bytes,
    }
}

/// A tightly packed reference image in `format` whose pixel (x, y) has the channels
/// `rgba(x, y)` (see [`Image8::from_fn`]).
#[cfg(test)]
pub(crate) fn image(
    width: u32,
    height: u32,
    format: DrmFourcc,
    rgba: impl FnMut(u32, u32) -> [u8; 4],
) -> Image8 {
    Image8::from_fn(width, height, fourcc_to_gpu(format), rgba)
}

/// An empty `width`x`height` reference frame in `format`.
#[cfg(test)]
pub(crate) fn ref_frame(width: u32, height: u32, format: DrmFourcc) -> RefFrame {
    RefFrame::new(width, height, fourcc_to_gpu(format))
}

/// A GBM buffer of `format` with exactly `modifier` on the test device, to render to.
#[cfg(test)]
pub(crate) fn render_buffer(
    env: &GpuTestEnv,
    width: u32,
    height: u32,
    format: DrmFourcc,
    modifier: DrmModifier,
) -> TestBuffer {
    env.buffers().allocate(
        width,
        height,
        fourcc_to_gpu(format),
        modifier_to_gpu(modifier),
        GbmUsage::Rendering,
    )
}

/// A XRGB8888 GBM buffer of `width` x `height` on the test device whose pixels are `rgb(x, y)`
/// (the RGB counterpart of [`export_ycbcr`]: known contents a client shows). Uses `LINEAR`
/// CPU writes when renderable; otherwise renders horizontal spans on `env.device()`.
#[cfg(test)]
pub(crate) fn painted_buffer(
    env: &GpuTestEnv,
    (width, height): (u32, u32),
    rgb: impl Fn(u32, u32) -> [u8; 3],
) -> TestBuffer {
    let modifier = modifier_from_gpu(koke_gpu::testing::render_modifier(
        env.device(),
        koke_gpu::Fourcc::XRGB8888,
    ));
    let mut buffer = render_buffer(env, width, height, DrmFourcc::Xrgb8888, modifier);
    if modifier == DrmModifier::Linear {
        buffer.cpu_write(|x, y| {
            let [r, g, b] = rgb(x, y);
            [b, g, r, 0xff]
        });
        return buffer;
    }
    let planes = buffer.planes();
    let target = env
        .device()
        .import_dmabuf(&buffer.desc(&planes), koke_gpu::ForeignUsage::RenderTarget)
        .expect("painted_buffer render target");
    let mut s = env.device().begin_submission().expect("a slot");
    for y in 0..height {
        let mut x = 0;
        while x < width {
            let c = rgb(x, y);
            let start = x;
            while x < width && rgb(x, y) == c {
                x += 1;
            }
            let color = [
                f32::from(c[0]) / 255.0,
                f32::from(c[1]) / 255.0,
                f32::from(c[2]) / 255.0,
                1.0,
            ];
            let area = koke_gpu::PxRect {
                x: start as i32,
                y: y as i32,
                width: x - start,
                height: 1,
            };
            drop(
                s.render(
                    koke_gpu::Target::Foreign(&target),
                    koke_gpu::Load::Clear(color),
                    area,
                    &[],
                )
                .expect("painted_buffer clear"),
            );
        }
    }
    let fence = s.submit().expect("painted_buffer submit");
    assert_eq!(
        fence.wait_blocking(koke_gpu::testing::FENCE_WAIT).ok(),
        Some(true)
    );
    drop((target, planes));
    buffer
}

/// A dmabuf of the YCbCr `format` (NV12, P010) with exactly `modifier` that `gpu` allocates,
/// exports and fills with `picture`'s planes, as a video decoder fills a client's buffer
/// (koke-gpu's `GpuDevice::export_filled_ycbcr`).
///
/// # Panics
/// If the device cannot export or fill it.
#[cfg(test)]
pub(crate) fn export_ycbcr(
    gpu: &koke_gpu::GpuDevice,
    format: DrmFourcc,
    modifier: DrmModifier,
    picture: &koke_render::reference::YcbcrPicture,
) -> koke_gpu::ExportedDmabuf {
    let [luma, chroma] = picture.plane_bytes();
    gpu.export_filled_ycbcr(
        fourcc_to_gpu(format),
        modifier_to_gpu(modifier),
        picture.size(),
        &[&luma, &chroma],
    )
    .unwrap_or_else(|e| panic!("{format:?} {modifier:?}: {e}"))
}

/// A dmabuf of the RGB `format` with exactly `modifier` and one memory plane, of `extent`,
/// that `gpu` allocates and exports; its contents are undefined.
///
/// # Panics
/// If the device cannot export it.
#[cfg(test)]
pub(crate) fn export_rgb(
    gpu: &koke_gpu::GpuDevice,
    format: DrmFourcc,
    modifier: DrmModifier,
    extent: (u32, u32),
) -> koke_gpu::ExportedDmabuf {
    koke_gpu::testing::export_dmabuf(
        gpu,
        fourcc_to_gpu(format),
        modifier_to_gpu(modifier),
        1,
        extent,
    )
}

/// A dmabuf of `format` with exactly `modifier`, `planes` memory planes and `extent` that
/// `gpu` allocates and exports; its contents are undefined.
///
/// # Panics
/// If the device cannot export it.
#[cfg(test)]
pub(crate) fn export_planes(
    gpu: &koke_gpu::GpuDevice,
    format: DrmFourcc,
    modifier: DrmModifier,
    planes: u32,
    extent: (u32, u32),
) -> koke_gpu::ExportedDmabuf {
    koke_gpu::testing::export_dmabuf(
        gpu,
        fourcc_to_gpu(format),
        modifier_to_gpu(modifier),
        planes,
        extent,
    )
}

/// The pairs of `format` in `gpu`'s format table to sample (`render`: to render to): each
/// modifier, its memory planes and its largest extent.
#[cfg(test)]
pub(crate) fn table_pairs(
    gpu: &koke_gpu::GpuDevice,
    format: DrmFourcc,
    render: bool,
) -> Vec<(DrmModifier, u32, (u32, u32))> {
    let table = gpu.formats();
    let modifiers = if render {
        table.render_modifiers(fourcc_to_gpu(format))
    } else {
        table.sample_modifiers(fourcc_to_gpu(format))
    };
    modifiers
        .iter()
        .map(|i| (DrmModifier::from(i.modifier.0), i.planes, i.max_extent))
        .collect()
}

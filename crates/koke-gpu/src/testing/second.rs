// SPDX-License-Identifier: GPL-3.0-or-later
//! An independent Vulkan instance and device that reads or writes shared dmabufs, built on
//! koke-gpu's own safe API with its own `CoreAndSync` validation.

use koke_resource::census::Census;

use super::env::{open_device, settle, wait_for};
use super::shader::committed_shader;
use crate::device::{DrmNodeId, GpuDevice};
use crate::dmabuf::sync::{Access, export_sync_file};
use crate::dmabuf::{DmabufDesc, ForeignImage, ForeignUsage};
use crate::image::{Image, ImageDesc, ImageFormat, ImageUsage};
use crate::memory::MemoryCategory;
use crate::pipeline::{Blend, Geometry, Pipeline, PipelineDesc};
use crate::submit::{HostReadback, Input, Load, PxRect, Target};
use crate::sync::{RenderFence, SyncFile};

/// The heavy pass: 64x64 fragments of `HEAVY_ITERATIONS` hash steps each take about 20 ms
/// on the A770 (the spike measured 346312 iterations x 4096 invocations at 18 ms). The
/// shader caps the loop, so the pass stays far below the kernel's preemption timeout.
const HEAVY_SIZE: u32 = 64;
const HEAVY_ITERATIONS: u32 = 350_000;

/// A second, independent device (its own VkInstance and VkDevice).
#[derive(Debug)]
pub struct SecondDevice {
    /// `None` only while dropping.
    inner: Option<Inner>,
}

#[derive(Debug)]
struct Inner {
    device: GpuDevice,
    solid_bgra: Pipeline,
    solid_rgba: Pipeline,
    heavy: Pipeline,
    heavy_target: Image,
}

impl SecondDevice {
    /// The opaque color of the rectangle that [`SecondDevice::produce_fast_cleared`] draws,
    /// in exact 8-bit codes (204, 51, 102).
    pub const RECT_COLOR: [f32; 4] = [204.0 / 255.0, 51.0 / 255.0, 102.0 / 255.0, 1.0];

    /// Opens the device of `node` on a new instance.
    ///
    /// # Panics
    /// If the device cannot be opened or its test pipelines cannot be created.
    pub(crate) fn open(node: DrmNodeId) -> Self {
        let device = open_device(node, Census::default())
            .unwrap_or_else(|e| panic!("cannot open the second device: {e}"));
        let (quad, fullscreen) = (
            committed_shader("quad.vert.spv"),
            committed_shader("fullscreen.vert.spv"),
        );
        let (solid, heavy) = (
            committed_shader("solid.frag.spv"),
            committed_shader("heavy.frag.spv"),
        );
        let pipeline = |vertex, fragment, target, geometry| {
            device
                .create_pipeline(&PipelineDesc {
                    vertex,
                    fragment,
                    target,
                    blend: Blend::Replace,
                    geometry,
                })
                .unwrap_or_else(|e| panic!("a pipeline of the second device: {e}"))
        };
        let inner = Inner {
            solid_bgra: pipeline(quad, solid, ImageFormat::Bgra8Unorm, Geometry::Quad),
            solid_rgba: pipeline(quad, solid, ImageFormat::Rgba8Unorm, Geometry::Quad),
            heavy: pipeline(
                fullscreen,
                heavy,
                ImageFormat::Rgba8Unorm,
                Geometry::FullscreenTriangle,
            ),
            heavy_target: device
                .create_image(&ImageDesc {
                    width: HEAVY_SIZE,
                    height: HEAVY_SIZE,
                    format: ImageFormat::Rgba8Unorm,
                    usage: ImageUsage {
                        render_target: true,
                        ..ImageUsage::default()
                    },
                    opaque: false,
                    category: MemoryCategory::SceneBuffer,
                    mip_levels: 1,
                })
                .expect("the heavy pass target"),
            device,
        };
        Self { inner: Some(inner) }
    }

    fn inner(&self) -> &Inner {
        self.inner.as_ref().expect("live until dropped")
    }

    /// The device, for the G0 self-checks.
    #[cfg(all(test, feature = "gpu-tests"))]
    pub(crate) fn device(&self) -> &GpuDevice {
        &self.inner().device
    }

    /// Imports the dmabuf, waits for `EXPORT_SYNC_FILE(READ)` and reads it back: tightly
    /// packed rows of 4 bytes per pixel. The import is released before returning, so a
    /// read leaves no fds behind for the caller's leak checks.
    ///
    /// # Panics
    /// If any step fails.
    pub fn read_back(&self, d: &DmabufDesc<'_>) -> Vec<u8> {
        let pixels = self.submit_read(d, 0).wait();
        super::env::settle(&self.inner().device);
        pixels
    }

    /// Submits a bounded heavy pass (about 20 ms) followed by a read of the dmabuf, and
    /// attaches its fence with `IMPORT_SYNC_FILE(READ)`.
    ///
    /// # Panics
    /// If any step fails.
    pub fn begin_heavy_read(&self, d: &DmabufDesc<'_>) -> PendingRead {
        self.submit_read(d, 1)
    }

    /// As [`SecondDevice::begin_heavy_read`] with `passes` heavy passes (about 20 ms each)
    /// before the read, in one submission: a reader that keeps the dmabuf busy for long
    /// (a client whose GPU work on a buffer lasts seconds), each pass short enough to be
    /// preempted.
    ///
    /// # Panics
    /// If any step fails.
    pub fn begin_long_read(&self, d: &DmabufDesc<'_>, passes: u32) -> PendingRead {
        self.submit_read(d, passes)
    }

    fn submit_read(&self, d: &DmabufDesc<'_>, heavy_passes: u32) -> PendingRead {
        let inner = self.inner();
        let image = inner
            .device
            .import_dmabuf(d, ForeignUsage::Sampled)
            .unwrap_or_else(|e| panic!("the second device cannot import the dmabuf: {e}"));
        // `copy_to_host` waits for EXPORT_SYNC_FILE(READ) before the whole submission.
        let mut submission = inner.device.begin_submission().expect("a submit slot");
        for _ in 0..heavy_passes {
            // The dmabuf is an input of the heavy pass, so the transition to the copy waits
            // for the pass: the copy reads the dmabuf about 20 ms a pass after the submit.
            let full = full_rect((HEAVY_SIZE, HEAVY_SIZE));
            let inputs = [Input::Foreign(&image)];
            let mut pass = submission
                .render(
                    Target::Image(&inner.heavy_target),
                    Load::Discard,
                    full,
                    &inputs,
                )
                .expect("the heavy pass");
            pass.draw(&inner.heavy, &HEAVY_ITERATIONS.to_ne_bytes(), None)
                .expect("the heavy draw");
        }
        let readback = submission
            .copy_to_host(Input::Foreign(&image), full_rect(image.size()))
            .expect("a copy of the dmabuf");
        // The submit attaches its fence to the dmabuf with IMPORT_SYNC_FILE(READ).
        let fence = submission.submit().expect("the read submission");
        PendingRead {
            device: inner.device.clone(),
            fence,
            readback,
            _image: image,
        }
    }

    /// As a client: acquires the dmabuf from FOREIGN (UNDEFINED), clears it entirely with
    /// `color` (a fast clear on CCS modifiers), draws an opaque `draw_rect` of
    /// [`SecondDevice::RECT_COLOR`], releases it to FOREIGN (GENERAL) and attaches its fence
    /// with `IMPORT_SYNC_FILE(WRITE)`. Returns what a reader of the dmabuf must wait for.
    ///
    /// # Panics
    /// If any step fails.
    pub fn produce_fast_cleared(
        &self,
        d: &DmabufDesc<'_>,
        color: [f32; 4],
        draw_rect: PxRect,
    ) -> SyncFile {
        let inner = self.inner();
        let image = inner
            .device
            .import_dmabuf(d, ForeignUsage::RenderTarget)
            .unwrap_or_else(|e| panic!("the second device cannot import the dmabuf: {e}"));
        let pipeline = if image.vk_format() == ash::vk::Format::R8G8B8A8_UNORM {
            &inner.solid_rgba
        } else {
            &inner.solid_bgra
        };
        let mut submission = inner.device.begin_submission().expect("a submit slot");
        {
            let mut pass = submission
                .render(
                    Target::Foreign(&image),
                    Load::Clear(color),
                    full_rect(image.size()),
                    &[],
                )
                .expect("the clear pass");
            pass.draw(
                pipeline,
                &quad_push(draw_rect, image.size(), Self::RECT_COLOR),
                None,
            )
            .expect("the opaque rectangle");
        }
        let fence = submission.submit().expect("the client submission");
        match fence.try_export() {
            Ok(Some(file)) => file,
            Ok(None) => export_sync_file(image.dmabuf(), Access::Read)
                .unwrap_or_else(|e| panic!("EXPORT_SYNC_FILE(READ): {e}")),
            Err(e) => panic!("cannot duplicate the client's fence: {e}"),
        }
    }
}

impl Drop for SecondDevice {
    fn drop(&mut self) {
        let Some(inner) = self.inner.take() else {
            return;
        };
        let Inner {
            device,
            solid_bgra,
            solid_rgba,
            heavy,
            heavy_target,
        } = inner;
        drop((solid_bgra, solid_rgba, heavy, heavy_target));
        if std::thread::panicking() {
            return;
        }
        settle(&device);
        let diagnostics = device.diagnostics();
        assert!(
            device.destroy().is_ok(),
            "objects of the second device outlive it (a PendingRead?)"
        );
        let messages: Vec<String> = diagnostics
            .messages()
            .into_iter()
            .map(|m| format!("[{:?}] {}: {}", m.severity, m.id_name, m.text))
            .collect();
        assert_eq!(
            diagnostics.error_count(),
            0,
            "the second device reported validation errors:\n{}",
            messages.join("\n")
        );
    }
}

/// A read submitted by [`SecondDevice::begin_heavy_read`].
#[derive(Debug)]
pub struct PendingRead {
    device: GpuDevice,
    fence: RenderFence,
    readback: HostReadback,
    _image: ForeignImage,
}

impl PendingRead {
    /// The fence of the read, attached to the dmabuf as a read fence.
    pub fn fence(&self) -> &RenderFence {
        &self.fence
    }

    /// Waits for the read and returns the pixels: tightly packed rows of 4 bytes per pixel.
    ///
    /// # Panics
    /// If the read does not finish in time.
    pub fn wait(self) -> Vec<u8> {
        wait_for(&self.device, self.fence.point(), "the read");
        self.readback
            .bytes()
            .expect("a completed readback")
            .to_vec()
    }
}

fn full_rect(size: (u32, u32)) -> PxRect {
    PxRect {
        x: 0,
        y: 0,
        width: size.0,
        height: size.1,
    }
}

/// The push constants of quad.vert and solid.frag: the corners of `rect` normalized to
/// `size`, unused texture coordinates, and `color`.
fn quad_push(rect: PxRect, size: (u32, u32), color: [f32; 4]) -> Vec<u8> {
    let (w, h) = (size.0 as f32, size.1 as f32);
    let dst = [
        rect.x as f32 / w,
        rect.y as f32 / h,
        (rect.x as f32 + rect.width as f32) / w,
        (rect.y as f32 + rect.height as f32) / h,
    ];
    [dst, [0.0; 4], color]
        .iter()
        .flatten()
        .flat_map(|v| v.to_ne_bytes())
        .collect()
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The test client's dmabufs of 10-bit RGB and of YCbCr (m5b-plan 6.1's e2e; CP-M5b-1 (g),
//! J-2537): the client's own Vulkan device on the main device kokewm's dmabuf feedback names
//! (a render node, opened as the GPU tests open theirs, under the session's GPU slot) exports
//! each buffer, writes known codes into it, and has finished writing before the client sends
//! it with the offset and pitch the device gave each memory plane, as a decoder or a renderer
//! of a real client does. GBM cannot allocate NV12 or P010 on iris (m5b Y0a).

use std::num::NonZeroU32;
use std::time::Duration;

use koke_gpu::{
    DeviceEpoch, DeviceOptions, DrmNodeId, ExportError, ExportedDmabuf, ForeignUsage, Fourcc,
    GpuDevice, Load, Modifier, PxRect, Target, Validation,
};
use koke_render::reference::YcbcrPicture;
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;
use kokewm_core::testkit::client::{DmabufSpec, DmabufSpecPlane};

use crate::deadline::poll;

/// How long the device may take to finish its writes.
const WRITES: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(5);

/// The test client's device.
pub(crate) struct ClientDevice {
    device: GpuDevice,
}

/// A dmabuf the client's device exported and filled.
pub(crate) struct ClientDmabuf {
    export: ExportedDmabuf,
    extent: (u32, u32),
    format: Fourcc,
    modifier: Modifier,
}

impl ClientDmabuf {
    /// The `zwp_linux_buffer_params_v1` of the buffer: each memory plane's own duplicate of
    /// the one buffer object's fd, with the plane's offset and pitch.
    pub(crate) fn spec(&self) -> DmabufSpec {
        DmabufSpec {
            width: i32::try_from(self.extent.0).expect("a small width"),
            height: i32::try_from(self.extent.1).expect("a small height"),
            fourcc: self.format.0,
            modifier: self.modifier.0,
            planes: self
                .export
                .planes()
                .iter()
                .map(|p| DmabufSpecPlane {
                    fd: p
                        .fd
                        .try_clone_to_owned()
                        .expect("a duplicate of the plane's fd"),
                    offset: p.offset,
                    stride: p.stride,
                })
                .collect(),
        }
    }
}

impl ClientDevice {
    /// Opens the device of the DRM node `main_device` (a `dev_t`: the dmabuf feedback's main
    /// device), validated (core and sync).
    ///
    /// # Panics
    /// If it cannot be opened.
    pub(crate) fn open(main_device: u64) -> Self {
        let device = GpuDevice::open(DeviceOptions {
            node: DrmNodeId::from_dev(main_device),
            census: Census::default(),
            validation: Validation::CoreAndSync,
            max_in_flight: NonZeroU32::new(4).expect("not zero"),
            epoch: DeviceEpoch::FIRST,
            timeline_from: GpuPoint::ZERO,
        })
        .unwrap_or_else(|e| panic!("the client's device on {main_device:#x}: {e}"));
        Self { device }
    }

    /// A dmabuf of the YCbCr `format` (NV12, P010) with exactly `modifier` holding
    /// `picture`'s codes, the device's writes done; `Unsupported` if the device does not
    /// export it.
    pub(crate) fn ycbcr(
        &self,
        format: Fourcc,
        modifier: Modifier,
        picture: &YcbcrPicture,
    ) -> Result<ClientDmabuf, ExportError> {
        let [luma, chroma] = picture.plane_bytes();
        let export =
            self.device
                .export_filled_ycbcr(format, modifier, picture.size(), &[&luma, &chroma])?;
        self.finish_writes();
        Ok(ClientDmabuf {
            export,
            extent: picture.size(),
            format,
            modifier,
        })
    }

    /// A dmabuf of the 10-bit RGB `format` with exactly `modifier`, of `extent`, whose 4x4
    /// blocks hold the 10-bit codes `codes` gives the block's top-left pixel (red, green,
    /// blue and the 2-bit alpha), written through the device's render target as a client's
    /// renderer writes, the writes done.
    ///
    /// # Panics
    /// If the device cannot export, import or write it, or `extent` has a side that is not a
    /// multiple of 4.
    pub(crate) fn rgb10(
        &self,
        format: Fourcc,
        modifier: Modifier,
        extent: (u32, u32),
        codes: impl Fn(u32, u32) -> [u32; 4],
    ) -> ClientDmabuf {
        assert!(extent.0.is_multiple_of(4) && extent.1.is_multiple_of(4));
        let export = koke_gpu::testing::export_dmabuf(&self.device, format, modifier, 1, extent);
        {
            let planes = export.planes();
            let writer = self
                .device
                .import_dmabuf(&export.desc(&planes), ForeignUsage::RenderTarget)
                .unwrap_or_else(|e| panic!("{format:?} {modifier:?} as a render target: {e}"));
            let mut s = self.device.begin_submission().expect("a submission");
            for y in (0..extent.1).step_by(4) {
                for x in (0..extent.0).step_by(4) {
                    let [r, g, b, a] = codes(x, y);
                    let [r, g, b] = [r, g, b].map(|c| c as f32 / 1023.0);
                    let block = PxRect {
                        x: x as i32,
                        y: y as i32,
                        width: 4,
                        height: 4,
                    };
                    drop(
                        s.render(
                            Target::Foreign(&writer),
                            Load::Clear([r, g, b, a as f32 / 3.0]),
                            block,
                            &[],
                        )
                        .expect("a clear"),
                    );
                }
            }
            drop(s.submit().expect("the client's frame"));
        }
        self.finish_writes();
        ClientDmabuf {
            export,
            extent,
            format,
            modifier,
        }
    }

    /// Waits until every submission of the device has completed.
    ///
    /// # Panics
    /// If they have not within [`WRITES`].
    fn finish_writes(&self) {
        let target = self.device.last_submitted();
        let done = poll(WRITES, POLL, || {
            self.device.maintain().expect("the client's device");
            (self.device.completed().expect("the client's device") >= target).then_some(())
        });
        assert!(done.is_some(), "the client's writes within {WRITES:?}");
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! A YCbCr dmabuf for a client of a kokewm under test (m5b-plan E2's e2e
//! `nested_color_device_lost`): a device of the test's own, on the GPU tests' render node,
//! allocates, exports and fills it, as a video decoder fills a client's buffer (GBM cannot
//! allocate NV12 on iris, m5b Y0a).

use std::num::NonZeroU32;
use std::path::PathBuf;

use koke_gpu::{
    DeviceEpoch, DeviceOptions, DrmNodeId, ExportedDmabuf, Fourcc, GpuDevice, Modifier, Validation,
};
use koke_resource::census::Census;
use koke_resource::retire::GpuPoint;

use crate::testkit::client::{DmabufSpec, DmabufSpecPlane};

/// An NV12 dmabuf of LINEAR layout, filled, and the device that made it.
pub struct YcbcrExport {
    // Dropped before the device.
    export: ExportedDmabuf,
    size: (u32, u32),
    _device: GpuDevice,
}

impl YcbcrExport {
    /// An NV12 dmabuf of `size` (even sides) with a Y ramp and constant chroma, on the render
    /// node of `KOKE_GPU_NODE` (default `/dev/dri/renderD128`), the GPU tests' node.
    ///
    /// # Panics
    /// If the node has no device that exports and fills NV12.
    pub fn nv12(size: (u32, u32)) -> Self {
        let path = std::env::var_os("KOKE_GPU_NODE")
            .map_or_else(|| PathBuf::from("/dev/dri/renderD128"), PathBuf::from);
        let node = DrmNodeId::from_path(&path)
            .unwrap_or_else(|e| panic!("cannot stat {}: {e}", path.display()));
        let device = GpuDevice::open(DeviceOptions {
            node,
            census: Census::default(),
            validation: Validation::Off,
            max_in_flight: NonZeroU32::MIN,
            epoch: DeviceEpoch::FIRST,
            timeline_from: GpuPoint::ZERO,
        })
        .unwrap_or_else(|e| panic!("cannot open the GPU of {}: {e}", path.display()));
        let (w, h) = size;
        let luma: Vec<u8> = (0..w * h).map(|i| 16 + (i % 200) as u8).collect();
        let chroma: Vec<u8> = (0..(w / 2) * (h / 2)).flat_map(|_| [96, 160]).collect();
        let export = device
            .export_filled_ycbcr(Fourcc::NV12, Modifier::LINEAR, size, &[&luma, &chroma])
            .unwrap_or_else(|e| panic!("cannot export a filled NV12 dmabuf: {e}"));
        Self {
            export,
            size,
            _device: device,
        }
    }

    /// The dmabuf as a client creates it (`zwp_linux_buffer_params_v1`), its fds duplicated.
    pub fn spec(&self) -> DmabufSpec {
        let planes = self.export.planes();
        DmabufSpec {
            width: i32::try_from(self.size.0).expect("a width"),
            height: i32::try_from(self.size.1).expect("a height"),
            fourcc: Fourcc::NV12.0,
            modifier: Modifier::LINEAR.0,
            planes: planes
                .iter()
                .map(|p| DmabufSpecPlane {
                    fd: p.fd.try_clone_to_owned().expect("dup a plane fd"),
                    offset: p.offset,
                    stride: p.stride,
                })
                .collect(),
        }
    }
}

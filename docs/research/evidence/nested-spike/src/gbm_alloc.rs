// SPDX-License-Identifier: GPL-3.0-or-later
//! GBM-allocated single-BO dmabufs with an explicitly requested modifier.

use std::os::fd::OwnedFd;

pub struct GbmBuffer {
    _bo: gbm::BufferObject<()>,
    pub fd: OwnedFd,
    pub fourcc: u32,
    pub modifier: u64,
    pub width: u32,
    pub height: u32,
    /// (offset, stride) per memory plane; all planes live in `fd`.
    pub planes: Vec<(u32, u32)>,
}

pub struct Gbm(gbm::Device<std::fs::File>);

impl Gbm {
    pub fn open(node: &std::path::Path) -> std::io::Result<Self> {
        let f = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(node)?;
        Ok(Self(gbm::Device::new(f)?))
    }

    /// Allocates with exactly `modifier`; a BO that came back with another modifier is an error
    /// (GBM may silently fall back to an implicit-modifier allocation).
    pub fn allocate(
        &self,
        w: u32,
        h: u32,
        fourcc: u32,
        modifier: u64,
        flags: gbm::BufferObjectFlags,
    ) -> Result<GbmBuffer, String> {
        let format =
            drm_fourcc::DrmFourcc::try_from(fourcc).map_err(|e| format!("fourcc: {e:?}"))?;
        let bo = self
            .0
            .create_buffer_object_with_modifiers2::<()>(
                w,
                h,
                format,
                [drm_fourcc::DrmModifier::from(modifier)].into_iter(),
                flags,
            )
            .map_err(|e| format!("gbm alloc {w}x{h} {modifier:#x}: {e}"))?;
        let got = u64::from(bo.modifier());
        if got != modifier {
            return Err(format!(
                "gbm returned modifier {got:#x}, asked for {modifier:#x}"
            ));
        }
        let fd = bo.fd().map_err(|e| format!("gbm fd: {e}"))?;
        let planes = (0..bo.plane_count() as i32)
            .map(|i| (bo.offset(i), bo.stride_for_plane(i)))
            .collect();
        Ok(GbmBuffer {
            _bo: bo,
            fd,
            fourcc,
            modifier,
            width: w,
            height: h,
            planes,
        })
    }
}

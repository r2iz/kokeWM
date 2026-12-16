// SPDX-License-Identifier: GPL-3.0-or-later
//! An allocator of dmabuf stand-ins in memfds, for tests without a GPU.

use std::io;

use rustix::fs::{MemfdFlags, ftruncate, memfd_create};
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::format::get_bpp;
use smithay::backend::allocator::{Allocator, Fourcc, Modifier};

/// Allocates one-plane, linearly laid out buffers in memfds.
///
/// A memfd stands in for a dmabuf: Smithay's `Dmabuf` accepts any fd and maps planes
/// with a plain mmap. The buffer is labelled with the first requested modifier (or
/// `Invalid` for an empty list), whatever its layout, so tests can exercise modifier
/// checks without a GPU.
#[derive(Debug, Default)]
pub struct MemfdAllocator {}

impl MemfdAllocator {
    /// A new allocator.
    pub fn new() -> Self {
        Self {}
    }
}

impl Allocator for MemfdAllocator {
    type Buffer = Dmabuf;
    type Error = io::Error;

    fn create_buffer(
        &mut self,
        width: u32,
        height: u32,
        fourcc: Fourcc,
        modifiers: &[Modifier],
    ) -> Result<Dmabuf, io::Error> {
        let invalid = |what: String| io::Error::new(io::ErrorKind::InvalidInput, what);
        if width == 0 || height == 0 {
            return Err(invalid(format!("empty buffer size {width}x{height}")));
        }
        let bytes_per_pixel = get_bpp(fourcc)
            .filter(|bits| bits % 8 == 0)
            .ok_or_else(|| invalid(format!("{fourcc} has no single-plane pixel size")))?
            / 8;
        let too_large = || invalid(format!("{width}x{height} {fourcc} is too large"));
        let stride = u32::try_from(bytes_per_pixel)
            .ok()
            .and_then(|b| b.checked_mul(width))
            .ok_or_else(too_large)?;
        let len = u64::from(stride) * u64::from(height);
        let size = (
            i32::try_from(width).map_err(|_| too_large())?,
            i32::try_from(height).map_err(|_| too_large())?,
        );

        let fd = memfd_create("kokewm-testkit-dmabuf", MemfdFlags::CLOEXEC)?;
        ftruncate(&fd, len)?;
        let modifier = modifiers.first().copied().unwrap_or(Modifier::Invalid);
        let mut builder = Dmabuf::builder(size, fourcc, modifier, DmabufFlags::empty());
        builder.add_plane(fd, 0, stride);
        builder
            .build()
            .ok_or_else(|| invalid("the dmabuf builder rejected the memfd plane".to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use smithay::backend::allocator::dmabuf::DmabufMappingMode;
    use smithay::backend::allocator::{Allocator, Buffer, Fourcc, Modifier};

    use super::MemfdAllocator;
    use crate::drm_modifiers::I915_4_TILED_DG2_RC_CCS;

    #[test]
    fn allocates_a_mappable_buffer_of_the_requested_size_and_format() {
        let buffer = MemfdAllocator::new()
            .create_buffer(16, 8, Fourcc::Argb8888, &[Modifier::Linear])
            .expect("a memfd buffer");

        assert_eq!(buffer.size(), (16, 8).into());
        assert_eq!(buffer.format().code, Fourcc::Argb8888);
        assert_eq!(buffer.format().modifier, Modifier::Linear);
        assert_eq!(buffer.num_planes(), 1);
        assert_eq!(buffer.strides().collect::<Vec<_>>(), [64]);
        assert_eq!(buffer.offsets().collect::<Vec<_>>(), [0]);
        let mapping = buffer
            .map_plane(0, DmabufMappingMode::READ | DmabufMappingMode::WRITE)
            .expect("a memfd maps like a dmabuf");
        assert!(mapping.length() >= 64 * 8, "{}", mapping.length());
    }

    #[test]
    fn labels_the_buffer_with_the_first_requested_modifier() {
        let mut alloc = MemfdAllocator::new();
        let tiled = alloc
            .create_buffer(
                4,
                4,
                Fourcc::Xrgb8888,
                &[I915_4_TILED_DG2_RC_CCS, Modifier::Linear],
            )
            .expect("a memfd buffer");
        let implicit = alloc
            .create_buffer(4, 4, Fourcc::Xrgb8888, &[])
            .expect("a memfd buffer");

        assert_eq!(tiled.format().modifier, I915_4_TILED_DG2_RC_CCS);
        assert_eq!(implicit.format().modifier, Modifier::Invalid);
    }

    #[test]
    fn rejects_empty_sizes_and_formats_without_a_pixel_size() {
        let mut alloc = MemfdAllocator::new();

        for (w, h, format) in [
            (0, 4, Fourcc::Argb8888),
            (4, 0, Fourcc::Argb8888),
            (4, 4, Fourcc::Nv12),
        ] {
            let result = alloc.create_buffer(w, h, format, &[Modifier::Linear]);
            let err = result.expect_err("must be rejected");
            assert_eq!(
                err.kind(),
                std::io::ErrorKind::InvalidInput,
                "{w}x{h} {format}: {err}"
            );
        }
    }
}

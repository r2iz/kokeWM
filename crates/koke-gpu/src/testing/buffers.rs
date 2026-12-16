// SPDX-License-Identifier: GPL-3.0-or-later
//! GBM buffers for tests, allocated with explicit modifiers.

use std::fs::File;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::Path;

use crate::dmabuf::{DmabufDesc, DmabufPlane};
use crate::format::{Fourcc, Modifier};

/// The GBM usage flags of a test buffer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GbmUsage {
    /// `GBM_BO_USE_RENDERING`.
    Rendering,
    /// `GBM_BO_USE_SCANOUT | GBM_BO_USE_RENDERING`, as on the TTY.
    ScanoutRendering,
}

impl GbmUsage {
    fn flags(self) -> gbm::BufferObjectFlags {
        match self {
            GbmUsage::Rendering => gbm::BufferObjectFlags::RENDERING,
            GbmUsage::ScanoutRendering => {
                gbm::BufferObjectFlags::SCANOUT | gbm::BufferObjectFlags::RENDERING
            }
        }
    }
}

/// Allocates GBM buffers on the render node of the test device.
pub struct TestBuffers {
    gbm: gbm::Device<File>,
}

impl std::fmt::Debug for TestBuffers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestBuffers").finish_non_exhaustive()
    }
}

impl TestBuffers {
    /// GBM on the device node at `node`.
    ///
    /// # Panics
    /// If the node cannot be opened or GBM cannot use it.
    pub(crate) fn open(node: &Path) -> Self {
        let file = File::options()
            .read(true)
            .write(true)
            .open(node)
            .unwrap_or_else(|e| panic!("cannot open {}: {e}", node.display()));
        let gbm = gbm::Device::new(file)
            .unwrap_or_else(|e| panic!("gbm_create_device({}): {e}", node.display()));
        Self { gbm }
    }

    /// Allocates a buffer with exactly `modifier`. LINEAR is allocated as RENDERING with
    /// the modifier list `[LINEAR]` (the LINEAR flag with a modifier list is EINVAL).
    ///
    /// # Panics
    /// If GBM cannot allocate the buffer with exactly this modifier, or its planes are not
    /// one buffer object.
    pub fn allocate(
        &self,
        width: u32,
        height: u32,
        format: Fourcc,
        modifier: Modifier,
        usage: GbmUsage,
    ) -> TestBuffer {
        let what = format!(
            "GBM {width}x{height} {format:?} modifier {:#x} {usage:?}",
            modifier.0
        );
        let gbm_format = gbm::Format::try_from(format.0)
            .unwrap_or_else(|_| panic!("{what}: GBM does not know the format"));
        let bo = self
            .gbm
            .create_buffer_object_with_modifiers2::<()>(
                width,
                height,
                gbm_format,
                std::iter::once(gbm::Modifier::from(modifier.0)),
                usage.flags(),
            )
            .unwrap_or_else(|e| panic!("{what}: allocation failed: {e}"));
        let chosen = u64::from(bo.modifier());
        assert_eq!(chosen, modifier.0, "{what}: GBM chose modifier {chosen:#x}");
        let fd = bo
            .fd()
            .unwrap_or_else(|e| panic!("{what}: no dma-buf fd: {e}"));
        let planes = (0..bo.plane_count() as i32)
            .map(|plane| (bo.offset(plane), bo.stride_for_plane(plane)))
            .collect();
        TestBuffer {
            bo,
            fd,
            planes,
            width,
            height,
            format,
            modifier,
        }
    }
}

/// A GBM buffer object and its dmabuf fd (every plane is in this one BO).
pub struct TestBuffer {
    bo: gbm::BufferObject<()>,
    fd: OwnedFd,
    /// (offset, stride) per plane.
    planes: Vec<(u32, u32)>,
    width: u32,
    height: u32,
    format: Fourcc,
    modifier: Modifier,
}

impl std::fmt::Debug for TestBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestBuffer")
            .field("size", &(self.width, self.height))
            .field("format", &self.format)
            .field("modifier", &self.modifier)
            .field("planes", &self.planes)
            .finish_non_exhaustive()
    }
}

impl TestBuffer {
    /// The planes of the buffer, all on its one dmabuf fd, for [`TestBuffer::desc`].
    pub fn planes(&self) -> Vec<DmabufPlane<'_>> {
        self.planes
            .iter()
            .map(|&(offset, stride)| DmabufPlane {
                fd: self.fd.as_fd(),
                offset,
                stride,
            })
            .collect()
    }

    /// The buffer as a dmabuf to import, with `planes` from [`TestBuffer::planes`] (or
    /// planes a test changed on purpose).
    pub fn desc<'a>(&'a self, planes: &'a [DmabufPlane<'a>]) -> DmabufDesc<'a> {
        DmabufDesc {
            width: self.width,
            height: self.height,
            format: self.format,
            modifier: self.modifier,
            planes,
        }
    }

    /// The dmabuf fd.
    pub fn fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }

    /// The pixels read by the CPU through GBM (which waits for the buffer's fences),
    /// tightly packed rows of 4 bytes per pixel.
    ///
    /// # Panics
    /// If GBM cannot map the buffer.
    pub fn cpu_read(&self) -> Vec<u8> {
        let row = self.width as usize * 4;
        self.bo
            .map(0, 0, self.width, self.height, |m| {
                let stride = m.stride() as usize;
                m.buffer()
                    .chunks(stride)
                    .take(self.height as usize)
                    .flat_map(|line| line[..row].iter().copied())
                    .collect()
            })
            .expect("gbm_bo_map")
    }

    /// Writes each pixel's 4 bytes, `pixel(x, y)` in the format's byte order, through GBM,
    /// whose unmap flushes them for the device (a buffer of 4 bytes per pixel, as
    /// [`TestBuffer::cpu_read`] reads it).
    ///
    /// # Panics
    /// If GBM cannot map the buffer.
    pub fn cpu_write(&mut self, pixel: impl Fn(u32, u32) -> [u8; 4]) {
        let (width, height) = (self.width, self.height);
        self.bo
            .map_mut(0, 0, width, height, |m| {
                let stride = m.stride() as usize;
                for (y, line) in m
                    .buffer_mut()
                    .chunks_mut(stride)
                    .take(height as usize)
                    .enumerate()
                {
                    for (x, bytes) in line
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .take(width as usize)
                        .enumerate()
                    {
                        let (x, y) = (x as u32, y as u32);
                        bytes.copy_from_slice(&pixel(x, y));
                    }
                }
            })
            .expect("gbm_bo_map for writing");
    }
}

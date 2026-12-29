// SPDX-License-Identifier: GPL-3.0-or-later
//! The memory of the casts' PipeWire buffers (m3-plan P5): dmabufs from GBM on the render
//! node the renderer draws with (the modifiers the stream fixed), and memfds. It holds no
//! GPU device, so a device rebuild keeps it: the new device imports the same dmabufs.

use std::os::fd::OwnedFd;

use koke_pipewire::{AllocError, BufferAllocator, BufferMemory, Memory, Plane};
use rustix::fs::{MemfdFlags, SealFlags};
use smithay::backend::allocator::{Allocator as _, Buffer as _, Fourcc, Modifier};

use super::limits::Share;
use crate::app::nested::HostAllocator;

/// The allocator of a cast's buffers.
pub(crate) struct CastAllocator {
    /// GBM on the render node; none: memfds only.
    gbm: Option<HostAllocator>,
    /// The memory set aside for them.
    share: Share,
}

impl CastAllocator {
    /// Makes dmabufs with `gbm` (none: memfds only) and memfds, for as much as `share` takes.
    pub(crate) fn new(gbm: Option<HostAllocator>, share: Share) -> Self {
        Self { gbm, share }
    }

    /// Makes memfds alone, a budget of its own behind it.
    #[cfg(test)]
    pub(crate) fn memfds() -> Self {
        Self::new(None, super::limits::Budget::new().share())
    }
}

impl BufferAllocator for CastAllocator {
    fn makes_dmabufs(&self) -> bool {
        self.gbm.is_some()
    }

    fn reserve(&mut self, bytes: u64) -> Result<(), AllocError> {
        self.share.take(bytes)
    }

    fn dmabuf(
        &mut self,
        width: u32,
        height: u32,
        fourcc: u32,
        modifier: u64,
    ) -> Result<BufferMemory, AllocError> {
        let err = |e: Box<dyn std::error::Error + Send + Sync>| AllocError(e);
        let gbm = self
            .gbm
            .as_mut()
            .ok_or_else(|| err("no GBM device".into()))?;
        let format = Fourcc::try_from(fourcc).map_err(|e| err(Box::new(e)))?;
        let dmabuf = gbm
            .create_buffer(width, height, format, &[Modifier::from(modifier)])
            .map_err(|e| err(e.to_string().into()))?;
        let planes = dmabuf
            .handles()
            .zip(dmabuf.offsets())
            .zip(dmabuf.strides())
            .map(|((fd, offset), stride)| {
                Ok(Plane {
                    fd: fd.try_clone_to_owned()?,
                    offset,
                    stride,
                })
            })
            .collect::<std::io::Result<Vec<_>>>()
            .map_err(|e| err(Box::new(e)))?;
        Ok(BufferMemory {
            memory: Memory::Dmabuf {
                modifier: dmabuf.format().modifier.into(),
            },
            planes,
        })
    }

    fn memfd(&mut self, len: u64) -> Result<OwnedFd, AllocError> {
        let made = (|| {
            let fd = rustix::fs::memfd_create(
                "kokewm-screencast",
                MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
            )?;
            rustix::fs::ftruncate(&fd, len)?;
            // The consumer maps it: it must not shrink under the mapping.
            rustix::fs::fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::GROW)?;
            Ok::<_, rustix::io::Errno>(fd)
        })();
        made.map_err(|e| AllocError(Box::new(std::io::Error::from(e))))
    }
}

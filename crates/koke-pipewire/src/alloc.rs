// SPDX-License-Identifier: GPL-3.0-or-later
//! The memory of a stream's buffers, made by kokeWM (m3-plan P5): PipeWire asks for a
//! buffer while it negotiates, and the stream makes its memory at once through the app's
//! [`BufferAllocator`] (a dmabuf of the GPU's, or a memfd). koke-pipewire keeps the
//! descriptors PipeWire shares with the consumer; the app gets duplicates
//! ([`StreamEvent::Added`](crate::StreamEvent::Added)) to draw or write into.

use std::os::fd::OwnedFd;

use crate::format::Memory;

/// One plane of a buffer's memory.
#[derive(Debug)]
pub struct Plane {
    /// The memory (a dmabuf or a memfd).
    pub fd: OwnedFd,
    /// Where the plane starts in it, in bytes.
    pub offset: u32,
    /// The bytes of one of its rows.
    pub stride: u32,
}

/// The memory of one buffer.
#[derive(Debug)]
pub struct BufferMemory {
    /// What kind of memory, and its layout.
    pub memory: Memory,
    /// Its planes (one for a memfd and for the linear and tiled layouts).
    pub planes: Vec<Plane>,
}

impl BufferMemory {
    /// The same memory, through new descriptors.
    ///
    /// # Errors
    /// A descriptor could not be duplicated.
    pub fn try_clone(&self) -> std::io::Result<Self> {
        let planes = self
            .planes
            .iter()
            .map(|p| {
                Ok(Plane {
                    fd: p.fd.try_clone()?,
                    offset: p.offset,
                    stride: p.stride,
                })
            })
            .collect::<std::io::Result<_>>()?;
        Ok(Self {
            memory: self.memory,
            planes,
        })
    }
}

/// Makes the memory of a stream's buffers. Called while PipeWire negotiates, on the thread
/// that dispatches the stream.
pub trait BufferAllocator {
    /// Whether it makes dmabufs: without, a stream offers memfd buffers only.
    fn makes_dmabufs(&self) -> bool;

    /// Sets `bytes` aside for the stream's buffers, in place of what it had for them: asked for
    /// each format a consumer takes, before any memory of it is made, and for none (0) once a
    /// consumer gave its format up. A stream refused it ends.
    ///
    /// # Errors
    /// There is not as much; what was set aside before still is.
    fn reserve(&mut self, bytes: u64) -> Result<(), AllocError>;

    /// A dmabuf of `width` by `height` pixels of the DRM format `fourcc`, laid out with
    /// `modifier` (the stream tries its modifiers one at a time, in kokeWM's order: a
    /// driver given several picks its own favourite).
    ///
    /// # Errors
    /// No dmabuf of this layout could be made.
    fn dmabuf(
        &mut self,
        width: u32,
        height: u32,
        fourcc: u32,
        modifier: u64,
    ) -> Result<BufferMemory, AllocError>;

    /// A memfd of `len` bytes.
    ///
    /// # Errors
    /// None could be made.
    fn memfd(&mut self, len: u64) -> Result<OwnedFd, AllocError>;
}

/// The memory of a buffer could not be made.
#[derive(Debug, thiserror::Error)]
#[error("cannot make a buffer's memory: {0}")]
pub struct AllocError(#[source] pub Box<dyn std::error::Error + Send + Sync>);

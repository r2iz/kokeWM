// SPDX-License-Identifier: GPL-3.0-or-later
//! The error of the adapter.

use koke_gpu::{ImportFault, SyncError};
use koke_render::RenderError;
use smithay::backend::allocator::{Fourcc as DrmFourcc, Modifier as DrmModifier};
use smithay::reexports::wayland_server::protocol::wl_shm;
use smithay::wayland::shm::BufferAccessError;

/// A renderer operation of the adapter failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum VkSmithayError {
    /// koke-render failed.
    #[error(transparent)]
    Render(#[from] RenderError),
    /// The format and modifier are not allowed by the policy or not supported by the device.
    #[error("unsupported format {fourcc} with modifier {modifier:?}")]
    UnsupportedFormat {
        fourcc: DrmFourcc,
        modifier: DrmModifier,
    },
    /// The wl_shm format has no DRM format (a known one that memory textures lack is
    /// `UnsupportedFormat`).
    #[error("unsupported wl_shm format {0:?}")]
    UnsupportedShmFormat(wl_shm::Format),
    /// A texture size or region is negative, or too large to describe (a row past
    /// `u32::MAX` bytes).
    #[error("a texture size or region is negative or too large")]
    InvalidSize,
    /// The framebuffer size differs from the output size or from the scene size.
    #[error("the framebuffer size differs from the output size")]
    TargetSizeMismatch,
    /// The scene's contents are unknown and the frame does not redraw all of it.
    #[error("the frame does not repair a scene whose contents are unknown")]
    IncompleteSceneRepair,
    /// A sync point cannot be exported as a fence to wait for.
    #[error("the sync point cannot be exported")]
    NonExportableSync,
    /// A fence to wait for cannot be duplicated for a frame.
    #[error("a fence to wait for cannot be duplicated: {0}")]
    DupFence(#[source] std::io::Error),
    /// A fence to wait for is not a sync_file, or waiting for one failed.
    #[error(transparent)]
    Sync(#[from] SyncError),
    /// An shm buffer cannot be read.
    #[error(transparent)]
    ShmAccess(#[from] BufferAccessError),
    /// An shm buffer is larger than the device's largest texture; its pool was not read.
    #[error(
        "an shm buffer of {width}x{height} exceeds the largest texture of {}x{}",
        max.0,
        max.1
    )]
    ShmTooLarge {
        width: i32,
        height: i32,
        max: (u32, u32),
    },
    /// A texture was not issued by this renderer: one of an earlier renderer (before a
    /// device rebuild, ADR-021) or of another one.
    #[error("a texture of another renderer (device generation {epoch}) was used")]
    StaleTexture {
        /// The device generation of the renderer that issued the texture.
        epoch: u64,
    },
    /// The start-up check of a client format ran out of memory (ADR-029 decision 30; a
    /// check that runs out of time only leaves its pair out, J-2859): the renderer is not
    /// made.
    #[error("the start-up check of {fourcc:?} with modifier {modifier:?} failed: {outcome:?}")]
    ClientFormatCheck {
        fourcc: koke_gpu::Fourcc,
        modifier: koke_gpu::Modifier,
        outcome: koke_gpu::CheckOutcome,
    },
    /// A buffer imported as a dmabuf is not one.
    #[error("the buffer is not a dmabuf")]
    NotADmabuf,
    /// A layer frame was asked of an offscreen image that is not a layer (a snapshot).
    #[error("the offscreen image is not a layer")]
    NotALayer,
    /// A snapshot's draw was asked of an offscreen image that is not a snapshot (a layer).
    #[error("the offscreen image is not a snapshot")]
    NotASnapshot,
    /// The texture cannot be read back (`ExportMem`, testkit only).
    #[cfg(feature = "testkit")]
    #[error("the texture cannot be read back")]
    NotReadable,
}

impl VkSmithayError {
    /// Whose fault a failed import of a client's dmabuf is (koke-gpu's
    /// [`ImportError::fault`](koke_gpu::ImportError::fault)): a buffer that is not a dmabuf
    /// is the client's; a format or modifier the renderer does not sample, and any other
    /// failure but running out of a resource, is unusable.
    pub(crate) fn import_fault(&self) -> ImportFault {
        match self {
            Self::Render(RenderError::Import(e)) => e.fault(),
            Self::Render(RenderError::Gpu(e)) => e.fault(),
            Self::NotADmabuf => ImportFault::Client,
            _ => ImportFault::Unusable,
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The errors of koke-gpu. No external type but `std::io::Error` appears in them.

use std::io;

use ash::vk;

use crate::device::DrmNodeId;
use crate::format::{Fourcc, Modifier};
use crate::memory::MemoryCategory;

/// A device could not be opened.
#[derive(Debug, thiserror::Error)]
pub enum OpenError {
    /// The Vulkan loader could not be loaded.
    #[error("cannot load the Vulkan loader: {0}")]
    NoLoader(String),
    /// Validation was requested but the layer is not installed.
    #[error("the Vulkan validation layer is not available")]
    ValidationUnavailable,
    /// No device on `node` meets the requirements.
    #[error("no suitable Vulkan device for DRM node {node:?}: {reasons:?}")]
    NoSuitableDevice {
        /// The requested node.
        node: DrmNodeId,
        /// Why each candidate device was rejected.
        reasons: Vec<Unsuitable>,
    },
    /// A Vulkan call failed.
    #[error("{op} failed: VkResult {code}")]
    Vulkan {
        /// The failed call.
        op: &'static str,
        /// The `VkResult`.
        code: i32,
    },
}

/// Why a physical device was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unsuitable {
    /// The device name.
    pub device: String,
    /// The unmet requirements.
    pub missing: Vec<&'static str>,
}

/// A GPU operation failed.
#[derive(Debug, thiserror::Error)]
pub enum GpuError {
    /// Out of device or host memory.
    #[error("out of memory for {category:?}")]
    OutOfMemory {
        /// The category of the failed allocation.
        category: MemoryCategory,
    },
    /// The device was lost.
    #[error("the GPU device was lost")]
    DeviceLost,
    /// The resource was created by a device of another [`DeviceEpoch`](crate::DeviceEpoch):
    /// an object left from before a device-loss rebuild, given to the new device. Refused
    /// before anything is recorded, not a validation failure or undefined behavior; the
    /// owner rebuilds the object for the current generation (ADR-021).
    #[error("the resource belongs to another GPU device generation")]
    StaleDevice,
    /// Every submit slot is in flight, or another submission is being recorded.
    #[error("every submit slot is in flight, or another submission is being recorded")]
    Busy,
    /// The call violates a contract of the safe API.
    #[error("contract violation: {0}")]
    Contract(#[from] ContractError),
    /// A sync_file operation failed: a fence to wait for is not a sync_file, or the
    /// implicit fences of a dmabuf could not be exported.
    #[error(transparent)]
    Sync(#[from] SyncError),
    /// A Vulkan call failed.
    #[error("{op} failed: VkResult {code}")]
    Vulkan {
        /// The failed call.
        op: &'static str,
        /// The `VkResult`.
        code: i32,
    },
}

impl GpuError {
    /// The error of the failed Vulkan call `op`. Callers with a device use
    /// `DeviceShared::error`, which also remembers a device loss.
    pub(crate) fn vulkan(op: &'static str, e: vk::Result) -> Self {
        match e {
            vk::Result::ERROR_DEVICE_LOST => GpuError::DeviceLost,
            _ => GpuError::Vulkan {
                op,
                code: e.as_raw(),
            },
        }
    }

    /// The error of the failed Vulkan call `op` that allocates for `category`. Callers use
    /// `DeviceShared::allocation_error`, which also remembers a device loss.
    pub(crate) fn allocation(op: &'static str, e: vk::Result, category: MemoryCategory) -> Self {
        match e {
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY | vk::Result::ERROR_OUT_OF_HOST_MEMORY => {
                GpuError::OutOfMemory { category }
            }
            _ => Self::vulkan(op, e),
        }
    }
}

/// A call that would reach undefined behavior in Vulkan, rejected at run time.
#[derive(Debug, thiserror::Error)]
pub enum ContractError {
    /// The SPIR-V does not fit the shared pipeline layout.
    #[error("invalid shader: {0}")]
    InvalidShader(#[from] ShaderContractError),
    /// The push constants are longer than the pipeline declares.
    #[error("push constants of {got} bytes exceed {max}")]
    PushConstantsTooLarge {
        /// The declared size.
        max: u32,
        /// The given size.
        got: usize,
    },
    /// A texture was given to a pipeline that samples none.
    #[error("the pipeline declares no texture")]
    UndeclaredTexture,
    /// The pipeline samples a texture but none was given.
    #[error("the pipeline samples a texture but none was given")]
    MissingTexture,
    /// An upload was recorded after a render pass that is not marked before uploads
    /// ([`Submission::render_before_uploads`](crate::Submission::render_before_uploads)).
    #[error("uploads must precede the render passes not marked before uploads")]
    UploadAfterPass,
    /// A render pass marked before uploads was recorded after an upload or after a pass
    /// that is not marked: a submission records its marked passes, then its uploads, then
    /// its other passes (ADR-014 addendum M4, 4).
    #[error("a pass before uploads must precede the uploads and the other passes")]
    PassOrder,
    /// The image's format has no mip chain on this device: its optimally tiled images
    /// cannot be blitted with a linear filter (ADR-014 addendum M4, 7).
    #[error("the format cannot have a mip chain on this device")]
    MipsUnsupported,
    /// The render target is also an input of the pass: the same image, or an import of the
    /// same dma-buf buffer object.
    #[error("the render target is also an input")]
    TargetIsInput,
    /// A dma-buf buffer object is written through one import and used through another in
    /// one submission. Several imports of a buffer object may be read in one submission.
    #[error("a buffer object is written through one import and used through another")]
    AliasedImport,
    /// Two rectangles of one upload overlap: its copy must not write a texel twice
    /// (VUID-vkCmdCopyBufferToImage-pRegions-12483). Rectangles that only touch are
    /// disjoint.
    #[error("the rectangles of an upload overlap")]
    OverlappingRegions,
    /// Staging memory was staged before every one of its rows was handed out to be filled
    /// ([`UploadStaging::rows`](crate::UploadStaging::rows)): it would upload what the memory
    /// held before, another upload's pixels once memory is reused.
    #[error("the staging memory of an upload was not filled")]
    UnfilledStaging,
    /// A rectangle, index or length is out of range.
    #[error("{what} is out of bounds")]
    OutOfBounds {
        /// What is out of bounds.
        what: &'static str,
    },
    /// The pipeline's target format differs from the render target's.
    #[error("the pipeline format differs from the target format")]
    FormatMismatch,
    /// The resource lacks a usage the operation needs.
    #[error("missing usage: {needed}")]
    MissingUsage {
        /// The needed usage.
        needed: &'static str,
    },
    /// The resource was created by another device than the submission's, of the same
    /// [`DeviceEpoch`](crate::DeviceEpoch) (two devices opened independently). A resource of
    /// another generation is [`GpuError::StaleDevice`].
    #[error("the resource belongs to another GPU device")]
    WrongDevice,
    /// The render target is too shallow for the encode asked for: a PQ encode needs a
    /// 10-bit target.
    #[error("the render target is too shallow for the encode")]
    EncodeTarget,
    /// A multi-planar (YCbCr) import was given where one view of an RGB image is used: it is
    /// sampled through its plane views only.
    #[error("a multi-planar import is sampled through its plane views only")]
    PlanarImport,
    /// A color plane was given as a pass input ([`Input::Plane`](crate::Input::Plane)) of an
    /// import that has no view of it: an RGB import, or a plane past the format's.
    #[error("the import has no view of color plane {plane}")]
    ColorPlane {
        /// The plane asked for.
        plane: u32,
    },
}

/// Why a SPIR-V module does not fit the shared pipeline layout.
#[derive(Debug, thiserror::Error)]
pub enum ShaderContractError {
    /// The words are not a valid SPIR-V module.
    #[error("malformed SPIR-V: {0}")]
    Malformed(&'static str),
    /// A rule of the interface contract is violated.
    #[error("SPIR-V interface violation: {0}")]
    Interface(&'static str),
}

impl OpenError {
    /// The error of the failed Vulkan call `op` while opening a device.
    pub(crate) fn vulkan(op: &'static str, e: vk::Result) -> Self {
        OpenError::Vulkan {
            op,
            code: e.as_raw(),
        }
    }
}

/// A dmabuf could not be imported.
#[derive(Debug, thiserror::Error)]
pub enum ImportError {
    /// The device cannot use this format and modifier for the import's usage.
    #[error("unsupported format {format:?} with modifier {modifier:?}")]
    UnsupportedModifier {
        /// The format.
        format: Fourcc,
        /// The modifier.
        modifier: Modifier,
    },
    /// The number of planes does not match the modifier.
    #[error("the modifier has {expected} planes, {got} were given")]
    PlaneCount {
        /// The planes of the modifier.
        expected: u32,
        /// The given planes.
        got: u32,
    },
    /// The planes are not the same buffer object; only single-BO dmabufs are imported.
    #[error("the planes are not one buffer object")]
    PlaneLayout,
    /// A plane fd is not a dma-buf.
    #[error("a plane fd is not a dma-buf")]
    NotDmabuf,
    /// The dma-buf is smaller than its declared layout needs: the rows of a color plane
    /// (rounded to whole tile rows), or the start of an auxiliary plane, lie past its end.
    #[error("the dma-buf has {size} bytes, its layout needs {needed}")]
    BufferTooSmall {
        /// The size of the dma-buf.
        size: u64,
        /// The bytes the declared layout needs.
        needed: u64,
    },
    /// The row pitch of color plane `plane` is not a multiple of its texel size or of the
    /// modifier's tile pitch, or is too short for the plane's width.
    #[error("the stride of plane {plane} does not fit its texels, tiles or width")]
    Stride {
        /// The color plane.
        plane: u32,
    },
    /// Color plane `plane` overlaps an earlier color plane of the buffer object.
    #[error("plane {plane} overlaps another plane")]
    Offset {
        /// The color plane.
        plane: u32,
    },
    /// A 4:2:0 dmabuf of odd width or height whose layout cannot hold its image of even
    /// extent (Vulkan's multi-planar 4:2:0 images have even extents,
    /// `VUID-VkImageCreateInfo-format-04712`, `-04713`): a pitch shorter than the even width,
    /// or a BO that ends before the image's added row.
    #[error("a 4:2:0 dmabuf of {width}x{height} cannot hold its image of even extent")]
    SubsampledExtent {
        /// The width in pixels.
        width: u32,
        /// The height in pixels.
        height: u32,
    },
    /// Creating the view of color plane `plane` failed; what the import created before is
    /// destroyed.
    #[error("creating the view of plane {plane} failed: {source}")]
    ImportFailedAt {
        /// The color plane.
        plane: u32,
        /// The error.
        source: GpuError,
    },
    /// The size exceeds the device's limit for the format and modifier.
    #[error("the dmabuf is larger than the device supports")]
    TooLarge,
    /// The dmabuf's fd could not be duplicated (out of fds or memory).
    #[error("the dmabuf fd could not be duplicated: {0}")]
    FdDup(#[source] io::Error),
    /// A GPU operation failed.
    #[error(transparent)]
    Gpu(#[from] GpuError),
}

/// Whose an import's failure is ([`ImportError::fault`]): what a compositor answers the
/// client whose buffer it is.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ImportFault {
    /// The client's buffer is malformed: a plane is not a dma-buf, or its planes are not
    /// the modifier's.
    Client,
    /// A well-formed buffer this device does not import: its format, modifier, layout or
    /// size, or the driver, refuses it. Importing it again fails the same way.
    Unusable,
    /// A resource ran out (memory, fds) or the device failed meanwhile: the same buffer may
    /// import later. A caller tells a lost device apart by asking the device.
    Transient,
}

impl ImportError {
    /// Whose this failure is: the client's, the device's for good, or for now.
    pub fn fault(&self) -> ImportFault {
        match self {
            ImportError::NotDmabuf | ImportError::PlaneCount { .. } => ImportFault::Client,
            ImportError::UnsupportedModifier { .. }
            | ImportError::PlaneLayout
            | ImportError::BufferTooSmall { .. }
            | ImportError::Stride { .. }
            | ImportError::Offset { .. }
            | ImportError::SubsampledExtent { .. }
            | ImportError::TooLarge => ImportFault::Unusable,
            ImportError::FdDup(_) => ImportFault::Transient,
            ImportError::ImportFailedAt { source, .. } | ImportError::Gpu(source) => source.fault(),
        }
    }
}

impl GpuError {
    /// Whose this failure of an import is ([`ImportError::fault`]): running out of memory
    /// and a lost device are for now, a contract or another Vulkan error for good.
    pub fn fault(&self) -> ImportFault {
        match self {
            GpuError::OutOfMemory { .. } | GpuError::DeviceLost | GpuError::Busy => {
                ImportFault::Transient
            }
            GpuError::StaleDevice
            | GpuError::Contract(_)
            | GpuError::Sync(_)
            | GpuError::Vulkan { .. } => ImportFault::Unusable,
        }
    }
}

/// A dma-buf sync_file operation failed.
#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    /// The sync_file ioctl failed (its errno the source: EMFILE when out of fds).
    #[error("dma-buf sync_file ioctl failed: {0}")]
    Ioctl(#[source] io::Error),
    /// Polling the sync_file failed.
    #[error("polling a sync_file failed: {0}")]
    Poll(#[source] io::Error),
    /// The fd is not a dma-buf; no sync_file ioctl was made on it.
    #[error("the fd is not a dma-buf")]
    NotDmabuf,
}

/// A submission failed.
#[derive(Debug, thiserror::Error)]
pub enum SubmitError {
    /// The device was lost.
    #[error("the GPU device was lost")]
    DeviceLost,
    /// The work was queued but its sync_file could not be exported; do not present it. The
    /// failed call is the source (its VkResult: at EMFILE, TOO_MANY_OBJECTS or
    /// OUT_OF_HOST_MEMORY, no errno).
    #[error("the completion fence could not be exported: {0}")]
    FenceExport(#[source] GpuError),
    /// The work was queued but its fence could not be attached to the target; do not present it.
    #[error("the completion fence could not be attached to the target: {0}")]
    FenceAttach(#[source] SyncError),
    /// The submission could not be queued.
    #[error(transparent)]
    Gpu(#[from] GpuError),
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::{ContractError, GpuError, ImportError, ImportFault, SyncError};
    use crate::format::{Fourcc, Modifier};
    use crate::memory::MemoryCategory;

    /// Only a buffer that is not a dma-buf, or whose planes are not its modifier's, is the
    /// client's fault; what this device refuses of a valid buffer is unusable, and running
    /// out of fds or memory is for now (dog3: a Meet frame of odd size ended Firefox).
    #[test]
    fn an_import_failure_is_the_clients_only_for_a_malformed_buffer() {
        let oom = || GpuError::OutOfMemory {
            category: MemoryCategory::ImportedDmabuf,
        };
        let vulkan = || GpuError::Vulkan {
            op: "vkCreateImage(dmabuf)",
            code: -11,
        };
        let cases = [
            (ImportError::NotDmabuf, ImportFault::Client),
            (
                ImportError::PlaneCount {
                    expected: 2,
                    got: 1,
                },
                ImportFault::Client,
            ),
            (
                ImportError::UnsupportedModifier {
                    format: Fourcc::NV12,
                    modifier: Modifier(0x00ff_ffff_ffff_ffff),
                },
                ImportFault::Unusable,
            ),
            (ImportError::PlaneLayout, ImportFault::Unusable),
            (
                ImportError::BufferTooSmall { size: 1, needed: 2 },
                ImportFault::Unusable,
            ),
            (ImportError::Stride { plane: 0 }, ImportFault::Unusable),
            (ImportError::Offset { plane: 1 }, ImportFault::Unusable),
            (
                ImportError::SubsampledExtent {
                    width: 853,
                    height: 480,
                },
                ImportFault::Unusable,
            ),
            (ImportError::TooLarge, ImportFault::Unusable),
            (
                ImportError::FdDup(io::Error::from_raw_os_error(
                    rustix::io::Errno::MFILE.raw_os_error(),
                )),
                ImportFault::Transient,
            ),
            (ImportError::Gpu(oom()), ImportFault::Transient),
            (
                ImportError::ImportFailedAt {
                    plane: 1,
                    source: oom(),
                },
                ImportFault::Transient,
            ),
            (
                ImportError::Gpu(GpuError::DeviceLost),
                ImportFault::Transient,
            ),
            (ImportError::Gpu(vulkan()), ImportFault::Unusable),
            (
                ImportError::ImportFailedAt {
                    plane: 0,
                    source: vulkan(),
                },
                ImportFault::Unusable,
            ),
            (
                ImportError::Gpu(GpuError::Contract(ContractError::OutOfBounds {
                    what: "dmabuf size",
                })),
                ImportFault::Unusable,
            ),
        ];
        for (error, fault) in cases {
            assert_eq!(error.fault(), fault, "{error}");
        }
    }

    /// judgment-log 135 (J-10123): a sync_file operation's errno is its source, so that a
    /// caller can tell a failure for want of fds (EMFILE) by walking the chain; the text is
    /// unchanged.
    #[test]
    fn a_sync_errors_io_error_is_its_source() {
        use std::error::Error as _;

        let emfile = || io::Error::from_raw_os_error(24);
        for error in [SyncError::Ioctl(emfile()), SyncError::Poll(emfile())] {
            let source = error.source().expect("the io::Error");
            let io = source.downcast_ref::<io::Error>().expect("an io::Error");
            assert_eq!(io.raw_os_error(), Some(24), "{error}");
            assert!(
                error.to_string().ends_with(&emfile().to_string()),
                "{error}"
            );
        }
        let gpu = GpuError::Sync(SyncError::Ioctl(emfile()));
        let chain = std::iter::successors(Some(&gpu as &(dyn std::error::Error + 'static)), |&e| {
            e.source()
        });
        assert!(
            chain
                .filter_map(|e| e.downcast_ref::<io::Error>())
                .any(|e| e.raw_os_error() == Some(24)),
            "{gpu}"
        );
    }

    /// The same for a submission whose completion fence could not be exported or attached
    /// (judgment-log 135.7): the failed call is the source, so a chain walk reaches the
    /// `vkGetSemaphoreFdKHR(SYNC_FD)` that runs out of fds; the text is unchanged.
    #[test]
    fn a_fence_failures_error_is_its_source() {
        use std::error::Error as _;

        let export = super::SubmitError::FenceExport(GpuError::Vulkan {
            op: "vkGetSemaphoreFdKHR(SYNC_FD)",
            code: -10,
        });
        let source = export.source().expect("the GpuError");
        assert!(
            matches!(
                source.downcast_ref::<GpuError>(),
                Some(GpuError::Vulkan { code: -10, .. })
            ),
            "{export}"
        );
        assert_eq!(
            export.to_string(),
            "the completion fence could not be exported: vkGetSemaphoreFdKHR(SYNC_FD) failed: \
             VkResult -10"
        );

        let attach = super::SubmitError::FenceAttach(SyncError::NotDmabuf);
        let source = attach.source().expect("the SyncError");
        assert!(
            matches!(
                source.downcast_ref::<SyncError>(),
                Some(SyncError::NotDmabuf)
            ),
            "{attach}"
        );
    }
}

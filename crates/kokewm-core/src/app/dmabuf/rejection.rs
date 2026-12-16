// SPDX-License-Identifier: GPL-3.0-or-later
//! What kokeWM tells of a client's dmabuf that its import check rejected (dog3: Google
//! Meet's odd-sized frames ended Firefox with no reason in the log): the kind of the
//! rejection, the facts of the buffer, and one WARN line per client and kind (the client's
//! [`ClientState`](crate::app::client::ClientState) remembers which it was told). The line
//! carries only the buffer's format, modifier, size, plane and BO counts, the renderer's
//! error and the client's pid: no title, app id or path.

use std::collections::HashSet;
use std::os::fd::BorrowedFd;

use koke_gpu::{ImportError, ImportFault};
use koke_render::RenderError;
use smithay::backend::allocator::Buffer as _;
use smithay::backend::allocator::dmabuf::Dmabuf;

use crate::vk_smithay::error::VkSmithayError;

/// The kind of a rejection, by what was refused: one WARN line per client and kind.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum RejectionKind {
    /// A plane is not a dma-buf, or the planes are not the modifier's: the client's fault.
    Malformed,
    /// The format or modifier is not one the renderer samples.
    Format,
    /// A 4:2:0 buffer of odd size whose layout cannot hold its even image.
    Extent,
    /// A pitch, offset or BO size that the modifier's tiles do not fit.
    Layout,
    /// Planes in more than one BO (no `DISJOINT` import).
    Planes,
    /// Larger than the device imports.
    Size,
    /// Out of memory or fds.
    Resources,
    /// Another failure of the device or driver.
    Gpu,
}

impl RejectionKind {
    const ALL: [Self; 8] = [
        Self::Malformed,
        Self::Format,
        Self::Extent,
        Self::Layout,
        Self::Planes,
        Self::Size,
        Self::Resources,
        Self::Gpu,
    ];

    /// The kind of the renderer's error `e`.
    pub(crate) fn of(e: &VkSmithayError) -> Self {
        match e {
            VkSmithayError::UnsupportedFormat { .. } => Self::Format,
            VkSmithayError::Render(RenderError::Import(e)) => Self::of_import(e),
            VkSmithayError::Render(RenderError::Gpu(e)) => Self::of_gpu(e),
            VkSmithayError::NotADmabuf => Self::Malformed,
            _ => Self::Gpu,
        }
    }

    fn of_import(e: &ImportError) -> Self {
        match e {
            ImportError::NotDmabuf | ImportError::PlaneCount { .. } => Self::Malformed,
            ImportError::UnsupportedModifier { .. } => Self::Format,
            ImportError::SubsampledExtent { .. } => Self::Extent,
            ImportError::Stride { .. }
            | ImportError::Offset { .. }
            | ImportError::BufferTooSmall { .. } => Self::Layout,
            ImportError::PlaneLayout => Self::Planes,
            ImportError::TooLarge => Self::Size,
            ImportError::FdDup(_) => Self::Resources,
            ImportError::Gpu(e) | ImportError::ImportFailedAt { source: e, .. } => Self::of_gpu(e),
        }
    }

    fn of_gpu(e: &koke_gpu::GpuError) -> Self {
        match e {
            koke_gpu::GpuError::OutOfMemory { .. } => Self::Resources,
            _ => Self::Gpu,
        }
    }

    /// Its name in the log.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Malformed => "malformed",
            Self::Format => "format",
            Self::Extent => "extent",
            Self::Layout => "layout",
            Self::Planes => "planes",
            Self::Size => "size",
            Self::Resources => "resources",
            Self::Gpu => "gpu",
        }
    }

    /// Its bit in a client's set of kinds told ([`ClientState`](crate::app::client::ClientState)).
    pub(crate) fn bit(self) -> u32 {
        let index = Self::ALL
            .iter()
            .position(|&k| k == self)
            .expect("every kind is in ALL");
        1 << index
    }
}

/// What the import check says of a dmabuf it rejected: whose the failure is, its kind and
/// the renderer's error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Rejection {
    pub(crate) fault: ImportFault,
    pub(crate) kind: RejectionKind,
    pub(crate) error: String,
}

impl Rejection {
    /// The rejection of the renderer's error `e`, which is `fault`'s.
    pub(crate) fn new(fault: ImportFault, e: &VkSmithayError) -> Self {
        Self {
            fault,
            kind: RejectionKind::of(e),
            error: e.to_string(),
        }
    }

    /// What the client's buffer becomes: a `create` that fails (which ends a
    /// `create_immed` client) for the client's fault, a wl_buffer that is not drawn
    /// otherwise.
    fn answer(&self) -> &'static str {
        match self.fault {
            ImportFault::Client => "refused",
            ImportFault::Unusable => "created, not drawn",
            ImportFault::Transient => "created, retried when drawn",
        }
    }

    fn fault_name(&self) -> &'static str {
        match self.fault {
            ImportFault::Client => "client",
            ImportFault::Unusable => "unusable",
            ImportFault::Transient => "transient",
        }
    }
}

/// The facts of a client's dmabuf that its WARN line carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DmabufFacts {
    pub(crate) fourcc: String,
    pub(crate) modifier: String,
    pub(crate) size: (i32, i32),
    pub(crate) planes: usize,
    /// The distinct buffer objects of its plane fds (an fd that cannot be read counts as
    /// one of its own).
    pub(crate) bos: usize,
}

impl DmabufFacts {
    /// The facts of `d`.
    pub(crate) fn of(d: &Dmabuf) -> Self {
        let format = d.format();
        let planes: Vec<BorrowedFd<'_>> = d.handles().collect();
        let mut ids = HashSet::new();
        let mut unreadable = 0;
        for fd in &planes {
            match rustix::fs::fstat(fd) {
                Ok(stat) => {
                    ids.insert((stat.st_dev, stat.st_ino));
                }
                Err(_) => unreadable += 1,
            }
        }
        let size = d.size();
        Self {
            fourcc: format.code.to_string(),
            modifier: format!("{:?} ({:#x})", format.modifier, u64::from(format.modifier)),
            size: (size.w, size.h),
            planes: planes.len(),
            bos: ids.len() + unreadable,
        }
    }
}

/// Logs the WARN line of `rejection` of the dmabuf of `facts` from the client of `pid`.
pub(crate) fn warn(rejection: &Rejection, facts: &DmabufFacts, pid: Option<u32>) {
    tracing::warn!(
        pid = pid.unwrap_or(0),
        fault = rejection.fault_name(),
        kind = rejection.kind.as_str(),
        answer = rejection.answer(),
        fourcc = %facts.fourcc,
        modifier = %facts.modifier,
        size = %format_args!("{}x{}", facts.size.0, facts.size.1),
        planes = facts.planes,
        bos = facts.bos,
        error = %rejection.error,
        "dmabuf import rejected"
    );
}

#[cfg(test)]
mod tests {
    use koke_gpu::{GpuError, ImportError, MemoryCategory};
    use koke_render::RenderError;
    use smithay::backend::allocator::{Allocator, Fourcc, Modifier};

    use super::{DmabufFacts, RejectionKind};
    use crate::testkit::memfd::MemfdAllocator;
    use crate::vk_smithay::error::VkSmithayError;

    #[test]
    fn each_kind_has_its_own_bit_and_name() {
        let bits: Vec<u32> = RejectionKind::ALL.iter().map(|k| k.bit()).collect();
        let names: std::collections::HashSet<_> =
            RejectionKind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(bits.iter().fold(0, |a, b| a | b).count_ones(), 8);
        assert_eq!(names.len(), 8);
    }

    #[test]
    fn the_kind_is_what_was_refused() {
        let import = |e| VkSmithayError::Render(RenderError::Import(e));
        let cases = [
            (
                import(ImportError::SubsampledExtent {
                    width: 853,
                    height: 480,
                }),
                RejectionKind::Extent,
            ),
            (import(ImportError::PlaneLayout), RejectionKind::Planes),
            (import(ImportError::NotDmabuf), RejectionKind::Malformed),
            (
                import(ImportError::Stride { plane: 0 }),
                RejectionKind::Layout,
            ),
            (
                import(ImportError::FdDup(std::io::Error::from_raw_os_error(24))),
                RejectionKind::Resources,
            ),
            (
                VkSmithayError::Render(RenderError::Gpu(GpuError::OutOfMemory {
                    category: MemoryCategory::ImportedDmabuf,
                })),
                RejectionKind::Resources,
            ),
            (
                VkSmithayError::UnsupportedFormat {
                    fourcc: Fourcc::Nv12,
                    modifier: Modifier::Invalid,
                },
                RejectionKind::Format,
            ),
        ];
        for (e, kind) in cases {
            assert_eq!(RejectionKind::of(&e), kind, "{e}");
        }
    }

    /// Two planes of one memfd are one BO; the facts name the format and modifier.
    #[test]
    fn the_facts_count_the_buffer_objects() {
        let d = MemfdAllocator::new()
            .create_buffer(6, 4, Fourcc::Argb8888, &[Modifier::Linear])
            .expect("a memfd dmabuf");
        let facts = DmabufFacts::of(&d);
        assert_eq!(
            (facts.fourcc.as_str(), facts.size, facts.planes, facts.bos),
            ("AR24", (6, 4), 1, 1)
        );
        assert!(facts.modifier.ends_with("(0x0)"), "{}", facts.modifier);
    }
}

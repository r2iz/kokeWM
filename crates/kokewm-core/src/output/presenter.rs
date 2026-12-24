// SPDX-License-Identifier: GPL-3.0-or-later
//! The seam between an output's render state and its display target (frozen in M1a
//! stage 0; changes go through the integrator).

use std::error::Error;
use std::{fmt, io};

use koke_resource::retire::GpuPoint;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::renderer::element::{Id, RenderElement};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::{Bind, Renderer};
use smithay::output::Output;

use crate::backend::nested::HostError;
use crate::output::PlaneOutcome;

/// Draws an element list with a renderer and hands the frame to the display target (the
/// host window or KMS). The caller builds the element list.
pub(crate) trait OutputPresenter {
    /// What the display target needs per present besides the frame (nested: `CommitPlan`,
    /// DRM: `()`).
    type Commit;

    /// Resolve an armed surface to its color-managed element in this frame.
    fn resolve_async_owner(&mut self, _resolve: impl FnOnce(&Id) -> Option<Id>) {}

    /// Draws `elements` with `r` and presents the result.
    ///
    /// Smithay requires the bounds on `R`: `Window::render_elements` needs
    /// `TextureId: Clone + 'static`, `DrmCompositor::render_frame` needs
    /// `TextureId: Texture + 'static`, and boxing into [`PresentError::Render`] needs
    /// `Error: Send + Sync + 'static`.
    fn present<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        commit: Self::Commit,
    ) -> Result<PresentOutcome, PresentError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>;

    /// Forgets the contents of the presented buffers: the next frame is full.
    fn reset_buffer_ages(&mut self);

    /// The next frame queued is composited by the GPU (after a device rebuild, ADR-021 and
    /// ADR-028 decision 2, and after a frame that failed to render, judgment-log 143.2):
    /// until a frame with GPU work is queued, no plane shows a client buffer or a cursor
    /// directly and the primary plane is drawn in full. A presenter that composites every
    /// frame has nothing to do.
    fn composite_next(&mut self) {}

    /// Whether this presenter follows the mode, scale and transform of `output` (true for a
    /// presenter that keeps no output). `OutputRenderState` builds its presenter from its own
    /// `Output` handle and checks this in debug builds.
    fn follows(&self, _output: &Output) -> bool {
        true
    }
}

/// A per-output renderer that frames can be presented with. Each implementation extracts
/// the completion point in one place (a downcast to its fence type).
///
/// The bounds of the associated types are not written here (the `'static` of the GAT
/// leads to E0310 / E0521); they live on `OutputViewSource` and on `present`.
pub(crate) trait PresentRenderer: Renderer + Bind<Dmabuf> {
    /// The GPU point of the frame whose completion `sync` signals (`SyncPoint::get::<F>()`).
    fn completion_point(sync: &SyncPoint) -> Option<GpuPoint>;
}

/// A frame an output showed or will show, numbered by the output's presenter: each frame it
/// queues for display is 1 more than the one before (from 1), through device rebuilds,
/// resumes, color switches, DPMS and abandoned flips. Not a GPU point: a frame can have no
/// GPU work (ADR-028 decision 2).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct FrameId(pub(crate) u64);

/// Numbers the frames a presenter queues ([`FrameId`]).
#[derive(Debug, Default)]
pub(crate) struct FrameIds {
    last: u64,
}

impl FrameIds {
    /// The id of the frame queued now.
    ///
    /// # Panics
    /// After `u64::MAX` frames.
    pub(crate) fn next(&mut self) -> FrameId {
        self.last = self.last.checked_add(1).expect("FrameId overflow");
        FrameId(self.last)
    }
}

/// A frame a presenter queued for display: a handle the presenter, the pacing, the
/// presentation feedback and the recovery pass around and keep. What its planes showed comes
/// once, beside it ([`PresentOutcome::Queued`]), so that keeping the handle keeps no client
/// buffer alive.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PresentedFrame {
    pub(crate) id: FrameId,
    /// The GPU point its drawing completes at; `None` for a frame the GPU did no work for
    /// (its planes changed, or it shows the contents of an earlier frame again). Only the
    /// holds of what the GPU reads and the GPU times use it.
    pub(crate) gpu_work: Option<GpuPoint>,
}

/// The result of a present.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PresentOutcome {
    /// A frame was queued for display, and what it shows on the planes of its display
    /// target ([`PlaneOutcome`]; everything composited for a presenter without planes).
    Queued(PresentedFrame, PlaneOutcome),
    /// Nothing was damaged; nothing was queued or submitted.
    Skipped,
}

#[cfg(test)]
impl PresentOutcome {
    /// The queued frame; `None` if nothing was queued.
    pub(crate) fn frame(&self) -> Option<PresentedFrame> {
        match self {
            Self::Queued(frame, _) => Some(*frame),
            Self::Skipped => None,
        }
    }
}

/// A present failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PresentError {
    /// The frame's fence cannot be exported (Smithay's `needs_sync`).
    #[error("the render fence cannot be exported")]
    NonExportableRenderFence,
    /// No presentation buffer is free.
    #[error("no presentation buffer is free")]
    SwapchainExhausted,
    /// Rendering failed.
    #[error("rendering failed: {0}")]
    Render(Box<dyn Error + Send + Sync>),
    /// The host window failed before anything was drawn or submitted (a buffer of the frame
    /// could not be registered), so the frame has no GPU point and holds nothing. A frame the
    /// host does not take once it was submitted is [`Undelivered`](Self::Undelivered).
    #[error(transparent)]
    Host(#[from] HostError),
    /// The frame was submitted to the GPU, but the host did not take it. Whatever the frame
    /// samples must stay alive until `point`.
    #[error("the host did not take a submitted frame: {error}")]
    Undelivered {
        point: GpuPoint,
        #[source]
        error: HostError,
    },
    /// Queueing the frame on KMS failed.
    #[error("KMS rejected the frame: {0}")]
    Kms(Box<dyn Error + Send + Sync>),
    /// Allocating a presentation buffer failed.
    #[error("cannot allocate a presentation buffer: {0}")]
    Allocate(io::Error),
}

impl PresentError {
    /// The error and its causes on one line (`a: b: c`), for the log of a failed present: a
    /// render failure's cause is often several errors deep (judgment-log 143.2). A render or
    /// KMS failure is told from the error it wraps.
    pub(crate) fn with_causes(&self) -> WithCauses<'_> {
        WithCauses(self)
    }

    /// Whether rendering or queueing the frame failed because kokeWM is out of fds (EMFILE)
    /// or the system is (ENFILE), by the errno rule of [`for_want_of_fds`]: exporting or
    /// duplicating a sync_file or a dmabuf's fd, KMS's OUT_FENCE (judgment-log 135, F7); a
    /// sync_file export that Vulkan tells by a VkResult alone, when kokeWM's open fds were at
    /// its limit (`at_the_limit()`, judgment-log 135.7). The other kinds of failure never are,
    /// and the fd table is not sampled for them (G1c-fd-3).
    pub(crate) fn out_of_fds(&self, at_the_limit: impl FnOnce() -> bool) -> bool {
        match self {
            Self::Render(e) | Self::Kms(e) => for_want_of_fds(e.as_ref(), at_the_limit),
            _ => false,
        }
    }

    /// Whether KMS refused the frame for a commit before it that is not done yet (EBUSY).
    /// kokeWM queues no frame before its last flip: the commit is another's.
    pub(crate) fn kms_busy(&self) -> bool {
        let busy = rustix::io::Errno::BUSY.raw_os_error();
        match self {
            Self::Kms(e) => causes(e.as_ref()).filter_map(errno_of).any(|e| e == busy),
            _ => false,
        }
    }
}

/// Whether a failure with `error` was for want of fds: EMFILE or ENFILE anywhere in its chain;
/// not, when another errno is in it (W8-R3#2); and when no errno in the chain tells,
/// `at_the_limit()` (kokeWM's open fds were at its limit when it failed), sampled only then.
/// Only the errno counts, never the text. An `io::Error` that wraps another error
/// (`io::Error::other`) is looked into (W9#7).
pub(crate) fn for_want_of_fds(
    error: &(dyn Error + 'static),
    at_the_limit: impl FnOnce() -> bool,
) -> bool {
    let fd_errno = |errno| {
        errno == rustix::io::Errno::MFILE.raw_os_error()
            || errno == rustix::io::Errno::NFILE.raw_os_error()
    };
    causes(error).filter_map(errno_of).any(fd_errno) || (!carries_errno(error) && at_the_limit())
}

/// Whether an errno is anywhere in `error`'s chain, whichever: one that is not EMFILE or
/// ENFILE tells a failure that was not for want of fds, whatever kokeWM's open fds were.
fn carries_errno(error: &(dyn Error + 'static)) -> bool {
    causes(error).any(|e| errno_of(e).is_some())
}

/// `error` and its causes, outermost first. An `io::Error` that wraps another error
/// (`io::Error::other`, `io::Error::new`) is followed into it, which std's
/// `io::Error::source` skips.
fn causes<'a>(error: &'a (dyn Error + 'static)) -> impl Iterator<Item = &'a (dyn Error + 'static)> {
    std::iter::successors(Some(error), |&e| {
        e.downcast_ref::<io::Error>()
            .and_then(io::Error::get_ref)
            .map(|wrapped| wrapped as &(dyn Error + 'static))
            .or_else(|| e.source())
    })
}

/// The errno the error `e` itself is (an `io::Error` of the OS, or rustix's `Errno`), not
/// its causes'.
fn errno_of(e: &(dyn Error + 'static)) -> Option<i32> {
    e.downcast_ref::<io::Error>()
        .and_then(io::Error::raw_os_error)
        .or_else(|| {
            e.downcast_ref::<rustix::io::Errno>()
                .map(|errno| errno.raw_os_error())
        })
}

/// A present's error and its causes ([`PresentError::with_causes`]).
pub(crate) struct WithCauses<'a>(&'a PresentError);

impl fmt::Display for WithCauses<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let first: &(dyn Error + 'static) = match self.0 {
            PresentError::Render(e) | PresentError::Kms(e) => e.as_ref(),
            other => other,
        };
        write!(f, "{first}")?;
        let mut cause = first.source();
        while let Some(e) = cause {
            write!(f, ": {e}")?;
            cause = e.source();
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io;

    use koke_gpu::{ImportError, SyncError};
    use koke_render::RenderError;
    use smithay::backend::renderer::damage::Error as DamageError;

    use super::{PresentError, carries_errno};
    use crate::output::drm::ScanoutError;
    use crate::vk_smithay::VkSmithayError;

    fn errno(errno: rustix::io::Errno) -> io::Error {
        io::Error::from_raw_os_error(errno.raw_os_error())
    }

    fn emfile() -> io::Error {
        errno(rustix::io::Errno::MFILE)
    }

    /// F7 (judgment-log 135, J-10122): the two chains seen when kokeWM ran out of fds (the
    /// frame's sync_file export and a client dmabuf's fd dup) are out of fds, as are ENFILE
    /// and a KMS refusal for EMFILE.
    #[test]
    fn a_present_that_failed_for_want_of_fds_is_told_by_its_errno() {
        let sync_file = PresentError::Render(Box::new(DamageError::Rendering(
            VkSmithayError::Sync(SyncError::Ioctl(emfile())),
        )));
        let dup = PresentError::Render(Box::new(DamageError::Rendering(VkSmithayError::Render(
            RenderError::Import(ImportError::FdDup(emfile())),
        ))));
        let system = PresentError::Render(Box::new(DamageError::Rendering(
            VkSmithayError::DupFence(errno(rustix::io::Errno::NFILE)),
        )));
        let kms = PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(emfile()))));
        let kms_errno = PresentError::Kms(Box::new(rustix::io::Errno::MFILE));

        for error in [sync_file, dup, system, kms, kms_errno] {
            assert!(error.out_of_fds(|| false), "{error}: {error:?}");
        }
    }

    /// Other failures are not, also one whose text says so: only the errno counts.
    #[test]
    fn other_present_failures_are_not_for_want_of_fds() {
        let vulkan = PresentError::Render(Box::new(DamageError::Rendering(
            VkSmithayError::Render(RenderError::Gpu(koke_gpu::GpuError::Vulkan {
                op: "vkQueueSubmit",
                code: -4,
            })),
        )));
        let text =
            PresentError::Render("dma-buf sync_file ioctl failed: Too many open files".into());
        let kms_text = PresentError::Kms(Box::new(ScanoutError::Kms(
            "Too many open files (os error 24)".into(),
        )));
        let other_errno = PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(errno(
            rustix::io::Errno::INVAL,
        )))));

        for error in [
            vulkan,
            text,
            kms_text,
            other_errno,
            PresentError::SwapchainExhausted,
            PresentError::Allocate(emfile()),
        ] {
            assert!(!error.out_of_fds(|| false), "{error}: {error:?}");
        }
    }

    /// judgment-log 135.7: a render or KMS failure while kokeWM is at its open-file limit is
    /// for want of fds when no errno in its chain tells. Exporting a submission's completion
    /// fence (`vkGetSemaphoreFdKHR(SYNC_FD)`) makes an fd, and at EMFILE Vulkan tells only a
    /// VkResult (TOO_MANY_OBJECTS or OUT_OF_HOST_MEMORY), no errno. Away from the limit it is
    /// not, and the other kinds of failure never are. (W8-R3#2 amended the KMS case: it was
    /// an EINVAL, which says it was not for want of fds; it is a KMS failure without an errno.)
    #[test]
    fn a_failure_at_the_open_file_limit_is_for_want_of_fds() {
        let fence_export = || {
            PresentError::Render(Box::new(DamageError::Rendering(VkSmithayError::Render(
                RenderError::Submit(koke_gpu::SubmitError::FenceExport(
                    koke_gpu::GpuError::Vulkan {
                        op: "vkGetSemaphoreFdKHR(SYNC_FD)",
                        code: -10,
                    },
                )),
            ))))
        };
        let kms =
            || PresentError::Kms(Box::new(ScanoutError::Kms("KMS refused the commit".into())));

        for error in [fence_export(), kms()] {
            assert!(
                error.out_of_fds(|| true),
                "at the limit: {error}: {error:?}"
            );
            assert!(
                !error.out_of_fds(|| false),
                "away from it: {error}: {error:?}"
            );
        }
        for error in [
            PresentError::SwapchainExhausted,
            PresentError::Allocate(emfile()),
        ] {
            assert!(!error.out_of_fds(|| true), "{error}: {error:?}");
        }
    }

    /// G1c-fd-3: the fd table is sampled only when no errno tells: not for a failure whose
    /// chain has EMFILE, nor for a kind of failure that is never for want of fds; it is for
    /// a render failure that tells by a VkResult alone.
    #[test]
    fn the_fd_table_is_sampled_only_when_no_errno_tells() {
        let samples = Cell::new(0);
        let at_the_limit = || {
            samples.set(samples.get() + 1);
            true
        };
        let sync_file = PresentError::Render(Box::new(DamageError::Rendering(
            VkSmithayError::Sync(SyncError::Ioctl(emfile())),
        )));
        let fence_export = PresentError::Render(Box::new(DamageError::Rendering(
            VkSmithayError::Render(RenderError::Submit(koke_gpu::SubmitError::FenceExport(
                koke_gpu::GpuError::Vulkan {
                    op: "vkGetSemaphoreFdKHR(SYNC_FD)",
                    code: -10,
                },
            ))),
        )));

        assert!(sync_file.out_of_fds(at_the_limit));
        assert!(!PresentError::Allocate(emfile()).out_of_fds(at_the_limit));
        assert!(!PresentError::SwapchainExhausted.out_of_fds(at_the_limit));
        assert_eq!(samples.get(), 0, "the errno or the kind told");
        assert!(fence_export.out_of_fds(at_the_limit));
        assert_eq!(samples.get(), 1, "no errno told");
    }

    /// ADR-044: only a refusal of KMS's with EBUSY in its chain is one.
    #[test]
    fn a_frame_refused_with_ebusy_found_kms_busy() {
        let kms = |e: io::Error| PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(e))));
        assert!(kms(errno(rustix::io::Errno::BUSY)).kms_busy());
        assert!(!kms(errno(rustix::io::Errno::INVAL)).kms_busy());
        assert!(!PresentError::Kms(Box::new(ScanoutError::FlipPending)).kms_busy());
        assert!(!PresentError::Allocate(errno(rustix::io::Errno::BUSY)).kms_busy());
    }

    /// W8-R3#2: an errno in the chain that is not EMFILE or ENFILE tells a failure that was not
    /// for want of fds, whatever kokeWM's open fds are: the fd table is not sampled for it. A
    /// failure no errno tells of samples it once.
    #[test]
    fn out_of_fds_does_not_sample_for_an_errno_it_knows() {
        let einval = PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(errno(
            rustix::io::Errno::INVAL,
        )))));
        let rendering = PresentError::Render(Box::new(errno(rustix::io::Errno::NOMEM)));
        let samples = Cell::new(0);
        let errnoless =
            PresentError::Kms(Box::new(ScanoutError::Kms("KMS refused the commit".into())));

        assert!(!einval.out_of_fds(|| panic!("sampled the fd table")));
        assert!(!rendering.out_of_fds(|| panic!("sampled the fd table")));
        assert!(errnoless.out_of_fds(|| {
            samples.set(samples.get() + 1);
            true
        }));
        assert_eq!(samples.get(), 1, "sampled once");
    }

    /// W9#7: an errno inside an `io::Error` made with `io::Error::other` is seen (std's
    /// `io::Error::source` skips the error such an `io::Error` wraps), by `out_of_fds` and by
    /// `carries_errno`.
    #[test]
    fn an_errno_wrapped_in_io_error_other_is_seen() {
        let wrapped = |e: io::Error| {
            PresentError::Kms(Box::new(ScanoutError::Kms(Box::new(io::Error::other(e)))))
        };
        let einval = wrapped(errno(rustix::io::Errno::INVAL));
        let PresentError::Kms(einval_kms) = &einval else {
            unreachable!()
        };

        assert!(wrapped(emfile()).out_of_fds(|| panic!("sampled the fd table")));
        assert!(carries_errno(einval_kms.as_ref()), "{einval:?}");
        assert!(!einval.out_of_fds(|| panic!("sampled the fd table")));
    }
}

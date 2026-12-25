// SPDX-License-Identifier: GPL-3.0-or-later
//! The production scanout chain: Smithay's `DrmCompositor` on one KMS surface, with GBM
//! scanout buffers, and the CRTC's primary, overlay and cursor planes.
//!
//! Every operation is one Smithay call (`backend/drm/compositor/mod.rs` of the pinned
//! revision). Without a KMS device only the error mapping, the master check and the
//! translations to and from Smithay's types run (unit tests, and a render node in the GPU
//! tests); that it implements [`ScanoutChain`] at all is the compile contract. What the calls
//! do:
//! - `new` and `for_surface`: the surface's planes (primary, cursor, and the overlay planes
//!   at or above the primary's zpos that blend premultiplied as composition does:
//!   [`scanout_overlays`]; Smithay never writes their pixel blend mode, m5a-plan D5, and
//!   takes a plane below the primary as an underlay), the cursor plane's largest image
//!   ([`ScanoutChain::cursor_plane`]: the device's cursor size, while the CRTC has a cursor
//!   plane), a GBM
//!   allocator for the cursor plane's buffers (Smithay allocates one only when it puts a
//!   cursor on the plane, `:3233`), and a framebuffer exporter that imports client dmabufs
//!   made on the renderer's node (`NodeFilter::Node`, the node `linux-dmabuf` advertises), so
//!   that a client buffer can be scanned out. The cursor buffers and the client buffers'
//!   framebuffers are KMS objects of the DRM device: a GPU device rebuild keeps them, as it
//!   keeps the chain (ADR-021 decision 6). Which planes a frame may use is the frame's
//!   [`PlaneFlags`]: [`PlaneFlags::COMPOSITE`] composites every element as before.
//! - `draw`: `render_frame` with the [`FrameFlags`] of the frame's [`PlaneFlags`]
//!   ([`frame_flags`]; except for compatible NVIDIA RGB8 pairs, m5a-plan 3 の 2). Smithay
//!   assigns the planes first and renders the elements left into the next GBM buffer (P1).
//!   A render failure makes Smithay forget every buffer (`:2343`). The first frame of a
//!   swapchain buffer logs its format and modifier. Each frame shows the swapchain's format
//!   (`swapchain_format`): its buffer's, or the opaque format of the client buffer the
//!   primary plane took, since Smithay's primary plane takes a client buffer only in the
//!   swapchain's format (`:2993-3007`). What the planes took
//!   ([`PlaneOutcome`]) is read from Smithay's result (m5a-tables 3.1): the primary plane's
//!   element, the overlay and cursor elements and each element's presentation state
//!   ([`element_outcome`], [`cursor_outcome`]). A client buffer on the primary plane is no GPU
//!   work: its sync is signaled (its acquire was waited for before it was committed,
//!   `:227-239`). A swapchain frame is `rendered` when its buffer carries a GPU point after
//!   the last one the chain saw: a primary plane without damage keeps the previous frame's
//!   buffer and sync (`:2317-2324`), and a buffer shown with nothing drawn has no fence
//!   (`:2354-2365`). The points of a device rebuilt after a loss go on from the lost one's
//!   (ADR-021), so a new point is always greater.
//! - `queue`: `queue_frame`. While the surface has a commit pending (the first
//!   frame, and the first after `resume`), the commit is a blocking modeset whose flip event
//!   is queued before it returns. Otherwise it is a non-blocking page flip. The
//!   frame's fence is exported at the commit as its IN_FENCE_FD, or -1 without one. A
//!   refused modeset loses its errno in Smithay; AUTH_MAGIC on the surface's fd then tells a
//!   lost DRM master from an invalid configuration ([`drm_error`]).
//! - `flipped`: `frame_submitted`. `abandon_flip` (M2 O6, the flip pending
//!   across a suspend whose event did not come) is the same call.
//! - `forget_contents`: `reset_buffer_ages`; `resume`: `reset_state` (`:2534-2538`).
//! - `turn_off` (M2 O5, DPMS): `clear` (`:4085-4097`), a blocking ALLOW_MODESET commit that
//!   turns the CRTC, its connectors and planes off and drops the pending, queued and next
//!   frames; the surface's state is cleared, so the next queue is a modeset.
//! - `set_format`: `set_format` (`:2780-2801`) with a new RENDERING | SCANOUT GBM allocator
//!   and the [`ScanoutFormat`] of the depth, asked once more without RC_CCS_CC when KMS
//!   refuses it ([`ScanoutFormat::request`]). Smithay tests the new swapchain's first buffer
//!   in an ALLOW_MODESET TEST_ONLY commit (`test_format`, `:1459-1585`), commits nothing, and
//!   keeps the old swapchain on failure. The next frame logs its buffer again.
//! - `for_surface` and `follow` (M2 O1): a chain made with a static mode source (the
//!   surface's mode, untransformed, scale 1) and later given the `Output` to follow
//!   (`set_output_mode_source`, `:2804`).
//! - `try_vrr`: `try_vrr_without_modeset` (kokeWM's Smithay patch 13), a TEST_ONLY commit
//!   without ALLOW_MODESET of the CRTC's VRR_ENABLED alone; a value KMS takes stays pending
//!   without making the next commit a modeset, and the next page flip writes it (a failed
//!   flip, `reset_state` and `clear` put it back). While it waits (`vrr_change_pending`, the
//!   surface's), `render_frame` gives no empty frame, so a draw with nothing else changed
//!   carries it. `next_vrr` is `vrr_enabled`, the surface's pending value: the one the next
//!   commit or flip writes.
//! - `vrr_in_modeset`: `use_vrr` only while the surface's next commit is a modeset
//!   (`commit_pending`). Smithay then tests the value in an ALLOW_MODESET TEST_ONLY commit
//!   (its non-modeset test, which would take the value as the CRTC's without a commit, runs
//!   only when nothing waits for a commit) and keeps it pending for the modeset; a refused
//!   test (`TestFailed`, while the fd is the DRM master) changes nothing.

mod async_formats;

use std::io;
use std::os::fd::AsFd;

use koke_resource::retire::GpuPoint;
use rustix::io::Errno;
use smithay::backend::allocator::format::FormatSet;
use smithay::backend::allocator::gbm::{GbmAllocator, GbmBuffer, GbmBufferFlags, GbmDevice};
use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};
use smithay::backend::drm::compositor::{
    DrmCompositor, FrameError, FrameFlags, FrameSubmission, PrimaryPlaneElement, RenderFrameError,
    RenderFrameResult,
};
use smithay::backend::drm::exporter::gbm::{GbmFramebufferExporter, NodeFilter};
use smithay::backend::drm::{
    DrmDeviceFd, DrmError, DrmNode, DrmSurface, PlaneInfo, Planes, VrrTry as SmithayVrrTry,
};
use smithay::backend::renderer::Color32F;
use smithay::backend::renderer::element::{
    Kind, RenderElement, RenderElementPresentationState, RenderingReason, UnderlyingStorage,
};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::output::{Output, OutputModeSource, WeakOutput};
use smithay::reexports::drm::control::{self, Device as ControlDevice};
use smithay::utils::{Buffer as BufferCoords, Size, Transform};
use smithay::wayland::dmabuf::get_dmabuf;

use super::{
    DrawnFrame, Handed, PreparedFirst, PreparedScanout, Queued, ScanoutChain, ScanoutDepth,
    ScanoutError, ScanoutFormat, primary_framebuffer_format,
};
use crate::drm_modifiers;
use crate::output::vrr::{ModesetVrr, VrrTry};
use crate::output::{
    CursorOutcome, ElementOutcome, NotTakenAt, PlaneFlags, PlaneOutcome, PresentRenderer,
    PrimaryOutcome, RenderingFallback, ScannedOut,
};

/// The color of pixels no element covers.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// The DRM compositor of one connector. Its swapchain's allocator hands a configuration's
/// prepared first buffer out ([`PreparedFirst`]; a chain made otherwise holds none).
pub(crate) type GbmDrmCompositor = DrmCompositor<
    PreparedFirst<GbmAllocator<DrmDeviceFd>>,
    GbmFramebufferExporter<DrmDeviceFd>,
    (),
    DrmDeviceFd,
>;

/// The scanout buffers of one KMS surface.
#[derive(Debug)]
pub(crate) struct KmsScanout {
    compositor: GbmDrmCompositor,
    /// The allocator's device, for the swapchain of the next `set_format`.
    gbm: GbmDevice<DrmDeviceFd>,
    /// The formats the renderer draws, for the swapchain of the next `set_format`.
    render_formats: FormatSet,
    async_formats: Option<FormatSet>,
    prefer_async: bool,
    reselect_format: bool,
    trial: FormatTrial,
    /// The output whose mode, scale and transform the chain follows; none for a chain made
    /// with [`for_surface`](Self::for_surface) until it [`follow`](Self::follow)s one.
    mode_source: Option<WeakOutput>,
    logged_buffer: bool,
    /// The hand-over of a configuration's prepared first buffer ([`from_prepared`]), until
    /// the first frame of a swapchain checks it.
    ///
    /// [`from_prepared`]: Self::from_prepared
    first: Option<Handed>,
    /// The GPU point of the last frame the renderer drew into a buffer of the chain.
    last_rendered: Option<GpuPoint>,
    /// The swapchain's format as the latest frame showed it
    /// ([`ScanoutChain::swapchain_format`]).
    swapchain_format: Option<Format>,
    hdr_cursor: bool,
    /// The largest cursor image the CRTC's cursor plane shows; `None` without one.
    cursor_plane: Option<koke_geom::Size<i32, koke_geom::OutputPhysical>>,
}

/// Smithay tests a new swapchain with ALLOW_MODESET. Keep the working choice
/// until the first real flip confirms the change can also be made in place.
#[derive(Debug, Default)]
struct FormatTrial {
    previous: Option<ScanoutFormat>,
    probed: bool,
}

impl FormatTrial {
    fn begin(&mut self, previous: ScanoutFormat) {
        self.previous.get_or_insert(previous);
        self.probed = false;
    }

    fn finish<T>(&mut self, result: &Result<T, ScanoutError>) -> Option<ScanoutFormat> {
        if !self.probed {
            return None;
        }
        match result {
            Ok(_) => self.previous = None,
            Err(ScanoutError::Kms(_) | ScanoutError::Render(_)) => return self.previous.take(),
            Err(_) => {}
        }
        None
    }
}

impl KmsScanout {
    /// The chain of `surface`, following `output`'s mode, with 8-bit GBM buffers of the first
    /// of [`ScanoutDepth::fourccs`] that the primary plane and `render_formats` share.
    /// Smithay tests the first buffer with an ALLOW_MODESET TEST_ONLY commit, which can fail.
    /// The chain keeps `gbm` and `render_formats` for [`ScanoutChain::set_format`].
    ///
    /// Every plane of the surface's CRTC is the chain's (Smithay claims the cursor and
    /// overlay planes only for the frames it puts something on them), the cursor plane's
    /// buffers come from `gbm`, and client dmabufs made on `render_node` (the renderer's, as
    /// `linux-dmabuf` advertises it) can be scanned out; without it none can.
    pub(crate) fn new(
        output: &Output,
        surface: DrmSurface,
        gbm: &GbmDevice<DrmDeviceFd>,
        render_formats: FormatSet,
        cursor_size: Size<u32, BufferCoords>,
        render_node: Option<DrmNode>,
    ) -> Result<Self, ScanoutError> {
        let planes = ChainPlanes {
            cursor_size,
            render_node,
        };
        let mut chain =
            Self::on_mode_source(output.into(), surface, gbm, render_formats, planes, None)?;
        chain.mode_source = Some(output.downgrade());
        Ok(chain)
    }

    /// The chain of `surface` as [`new`](Self::new) makes it, before any `Output` follows the
    /// surface's mode: it draws the mode untransformed at scale 1 until it
    /// [`follow`](ScanoutChain::follow)s one (an output configurator makes the chain of a
    /// head before the app's output of the head is in the new mode).
    pub(crate) fn for_surface(
        surface: DrmSurface,
        gbm: &GbmDevice<DrmDeviceFd>,
        render_formats: FormatSet,
        cursor_size: Size<u32, BufferCoords>,
        render_node: Option<DrmNode>,
    ) -> Result<Self, ScanoutError> {
        let planes = ChainPlanes {
            cursor_size,
            render_node,
        };
        Self::on_mode_source(
            surface_mode(&surface),
            surface,
            gbm,
            render_formats,
            planes,
            None,
        )
    }

    /// The chain of `surface` as [`for_surface`](Self::for_surface) makes it, whose swapchain
    /// starts with `first`, the first buffer a configuration prepared and TESTed for the head
    /// (m5a-plan 4.8, ADR-028 決定 19): Smithay's `with_format` with `first`'s fourcc and
    /// modifier alone tests `first` itself in its ALLOW_MODESET TEST_ONLY commit, and the
    /// first frame is drawn into it ([`PreparedFirst`]). There is no fallback to the alpha
    /// fourcc or to other modifiers: the configuration chose them. [`ScanoutError::Kms`] if
    /// Smithay did not take `first` (its `test_format` allocated otherwise: a Smithay update
    /// changed it, `third_party/smithay/README.md`); the chain is not made then.
    pub(crate) fn from_prepared(
        surface: DrmSurface,
        gbm: &GbmDevice<DrmDeviceFd>,
        render_formats: FormatSet,
        cursor_size: Size<u32, BufferCoords>,
        render_node: Option<DrmNode>,
        first: PreparedScanout,
    ) -> Result<Self, ScanoutError> {
        let planes = ChainPlanes {
            cursor_size,
            render_node,
        };
        let (buffer, fb) = first.into_parts();
        let chain = Self::on_mode_source(
            surface_mode(&surface),
            surface,
            gbm,
            render_formats,
            planes,
            Some(buffer),
        );
        // Smithay made its own framebuffer of the buffer (`test_format`).
        drop(fb);
        chain
    }

    /// The chain of `surface` following `source` (see [`new`](Self::new)), starting with the
    /// prepared `first` buffer if there is one (see [`from_prepared`](Self::from_prepared)).
    fn on_mode_source(
        source: OutputModeSource,
        surface: DrmSurface,
        gbm: &GbmDevice<DrmDeviceFd>,
        render_formats: FormatSet,
        planes: ChainPlanes,
        first: Option<GbmBuffer>,
    ) -> Result<Self, ScanoutError> {
        let device = surface.device_fd().clone();
        let async_formats = async_formats::read(&surface);
        let surface_planes = surface.planes();
        let cursor_plane = (!surface_planes.cursor.is_empty())
            .then(|| {
                let side = |v: u32| i32::try_from(v).ok();
                koke_geom::Size::new(side(planes.cursor_size.w)?, side(planes.cursor_size.h)?).ok()
            })
            .flatten();
        let hdr_cursor = hdr_cursors(&surface_planes.cursor, |handle| {
            pixel_blend_mode(&surface, handle)
        });
        let crtc_planes = Planes {
            primary: surface_planes.primary.clone(),
            cursor: surface_planes.cursor.clone(),
            overlay: premultiplied_overlays(&surface),
        };
        if planes.render_node.is_none() {
            tracing::warn!("no render node: client buffers are never scanned out");
        }
        let allocator = || GbmAllocator::new(gbm.clone(), SCANOUT_BUFFERS);
        let exporter =
            GbmFramebufferExporter::new(gbm.clone(), NodeFilter::from(planes.render_node));
        let (compositor, first) = match first {
            None => {
                let compositor = DrmCompositor::new(
                    source,
                    surface,
                    Some(crtc_planes),
                    PreparedFirst::new(allocator()),
                    exporter,
                    ScanoutDepth::Bits8.fourccs(),
                    render_formats.clone(),
                    planes.cursor_size,
                    Some(gbm.clone()),
                );
                (compositor, None)
            }
            Some(buffer) => {
                let format = buffer.format();
                let prepared = PreparedFirst::holding(allocator(), buffer);
                let handed = prepared.handed();
                let compositor = DrmCompositor::with_format(
                    source,
                    surface,
                    Some(crtc_planes),
                    prepared,
                    exporter,
                    format.code,
                    [format.modifier],
                    planes.cursor_size,
                    Some(gbm.clone()),
                );
                (compositor, Some(handed))
            }
        };
        let compositor = compositor.map_err(|e| frame_error(e, || is_master(&device)))?;
        if first.as_ref().is_some_and(|handed| !handed.taken()) {
            return Err(ScanoutError::Kms(
                "Smithay did not take the prepared first buffer for its TEST".into(),
            ));
        }
        Ok(Self {
            compositor,
            gbm: gbm.clone(),
            render_formats,
            async_formats,
            prefer_async: false,
            reselect_format: false,
            trial: FormatTrial::default(),
            mode_source: None,
            logged_buffer: false,
            first,
            last_rendered: None,
            swapchain_format: None,
            cursor_plane,
            hdr_cursor,
        })
    }

    /// Queue the drawn frame. The second result is true only if KMS accepted
    /// PAGE_FLIP_ASYNC. Keep it with this frame until its normal flip event.
    ///
    /// The caller must check output policy, the fullscreen owner, its hint or override
    /// and the buffer driving the update before requesting async. Smithay checks
    /// KMS compatibility and falls back on the same frame. With `request_async`,
    /// a busy chain returns [`ScanoutError::FlipPending`] without queueing anything.
    /// Otherwise Smithay may defer the ordinary frame until the pending flip completes.
    pub(crate) fn queue_with_async(
        &mut self,
        request_async: bool,
    ) -> Result<(Queued, bool), ScanoutError> {
        let result = self.submit(request_async);
        self.finish_trial(&result);
        result
    }

    fn finish_trial<T>(&mut self, result: &Result<T, ScanoutError>) {
        if let Some(previous) = self.trial.finish(result) {
            tracing::warn!("restoring previous scanout modifiers after a failed frame");
            if let Err(e) = self.replace_swapchain(&previous) {
                tracing::warn!(%e, "could not restore previous scanout modifiers");
            }
        }
    }

    fn submit(&mut self, request_async: bool) -> Result<(Queued, bool), ScanoutError> {
        if !request_async {
            let modeset = self.compositor.surface().commit_pending();
            self.compositor
                .queue_frame(())
                .map_err(|e| frame_error(e, || is_master(self.compositor.surface())))?;
            return Ok((Queued { modeset }, false));
        }
        let submitted = self
            .compositor
            .submit_frame((), true)
            .map_err(|e| frame_error(e, || is_master(self.compositor.surface())))?;
        accepted_submission(submitted)
    }

    fn replace_swapchain(&mut self, format: &ScanoutFormat) -> Result<(), ScanoutError> {
        let allocator = PreparedFirst::new(GbmAllocator::new(self.gbm.clone(), SCANOUT_BUFFERS));
        self.compositor
            .set_format(
                allocator,
                format.fourcc(),
                format.modifiers().iter().copied(),
            )
            .map_err(|e| frame_error(e, || is_master(self.compositor.surface())))?;
        self.logged_buffer = false;
        self.reselect_format = false;
        if let Some(first) = &self.first {
            first.let_go();
        }
        Ok(())
    }

    /// Revisit the ordinary swapchain once per opt-in change, after any first buffer
    /// promised by a device-wide TEST has been used. A failed TEST keeps the old chain.
    fn apply_format_preference(&mut self) {
        if !self.reselect_format || self.first.is_some() || self.vrr_change_pending() {
            return;
        }
        self.reselect_format = false;
        let Ok(all) = ScanoutFormat::for_code(self.compositor.format(), &self.render_formats)
        else {
            return;
        };
        let candidate = if self.prefer_async {
            let code = ScanoutFormat::framebuffer_code(
                all.fourcc(),
                &self.compositor.surface().plane_info().formats,
            );
            let Some(choice) = self
                .async_formats
                .as_ref()
                .and_then(|set| all.for_async(set, code))
            else {
                return;
            };
            choice
        } else {
            all
        };
        let previous =
            ScanoutFormat::current(self.compositor.format(), self.compositor.modifiers());
        let mut replaced = false;
        let result = candidate.request(|format| {
            if format.matches_swapchain(
                &self.compositor.surface().plane_info().formats,
                self.compositor.modifiers(),
            ) {
                return Ok(());
            }
            self.replace_swapchain(format)?;
            replaced = true;
            Ok(())
        });
        match result {
            Ok(()) if replaced => self.trial.begin(previous),
            Ok(()) => {}
            Err(e) => {
                self.reselect_format =
                    matches!(e, ScanoutError::Inactive | ScanoutError::NotMaster);
                tracing::info!(%e, "keeping existing scanout modifiers");
            }
        }
    }

    /// The scanout format and the candidate modifiers (for the log and `--tty-check`).
    pub(crate) fn format(&self) -> (Fourcc, Vec<Modifier>) {
        (
            self.compositor.format(),
            self.compositor.modifiers().to_vec(),
        )
    }

    /// Logs the format and modifier of the swapchain's buffers, once per swapchain.
    fn log_buffer(&mut self, format: smithay::backend::allocator::Format) {
        if self.logged_buffer {
            return;
        }
        self.logged_buffer = true;
        if let Some(first) = self.first.take() {
            first.check_first_frame();
        }
        let candidates: Vec<String> = self
            .compositor
            .modifiers()
            .iter()
            .map(|&m| format!("{:#x}", u64::from(m)))
            .collect();
        tracing::info!(
            fourcc = %format.code,
            modifier = format_args!("{:#x}", u64::from(format.modifier)),
            modifier_name = drm_modifiers::name(format.modifier).as_deref(),
            candidates = ?candidates,
            "scanout buffer"
        );
    }
}

/// The name of the pixel blend mode in which a plane shows a premultiplied buffer as
/// composition does (KMS's `"pixel blend mode"`, m5a-plan 3 の 3).
const PREMULTIPLIED: &str = "Pre-multiplied";

/// Whether an overlay plane whose pixel blend mode is `mode` shows a client buffer, whose
/// alpha is premultiplied (Wayland's), as composition does: in [`PREMULTIPLIED`], or
/// without the property (`None`: KMS blends such a plane premultiplied). Smithay never writes
/// the property, so a plane another DRM master left in `Coverage` or `None` keeps it.
fn blends_premultiplied(mode: Option<&str>) -> bool {
    mode.is_none_or(|mode| mode == PREMULTIPLIED)
}

// Smithay can select any cursor plane and allocates linear ARGB8888 for it.
fn hdr_cursors(
    planes: &[PlaneInfo],
    blend: impl Fn(control::plane::Handle) -> io::Result<Option<String>>,
) -> bool {
    let format = Format {
        code: Fourcc::Argb8888,
        modifier: Modifier::Linear,
    };
    !planes.is_empty()
        && planes.iter().all(|p| {
            p.formats.contains(&format)
                && blend(p.handle).is_ok_and(|mode| blends_premultiplied(mode.as_deref()))
        })
}

/// The pixel blend mode `plane` has now, by its name; `None` without the property.
fn pixel_blend_mode(
    dev: &impl ControlDevice,
    plane: control::plane::Handle,
) -> io::Result<Option<String>> {
    for (&id, &raw) in dev.get_properties(plane)?.iter() {
        let info = dev.get_property(id)?;
        if info.name().to_bytes() != b"pixel blend mode" {
            continue;
        }
        let value_type = info.value_type();
        return Ok(match value_type.convert_value(raw) {
            control::property::Value::Enum(Some(mode)) => {
                Some(mode.name().to_string_lossy().into_owned())
            }
            // An unknown value is no mode that blends as composition does.
            _ => Some(String::new()),
        });
    }
    Ok(None)
}

/// The overlay planes of `surface` the chain may scan client buffers out on
/// ([`scanout_overlays`]).
fn premultiplied_overlays(surface: &DrmSurface) -> Vec<PlaneInfo> {
    scanout_overlays(surface.plane_info(), &surface.planes().overlay, |plane| {
        pixel_blend_mode(surface, plane)
    })
}

/// Of a CRTC's `overlays`, those the chain may scan client buffers out on: those Smithay
/// takes as overlays, at or above the zpos of the `primary` plane (Smithay compares
/// `zpos.unwrap_or_default()`; a plane below the primary is an underlay to it, which
/// ADR-028 decision 6 uses none of: cp-m5a-3-review E1-2), that blend premultiplied
/// ([`blends_premultiplied`], their mode read by `blend_mode`). A plane whose mode cannot be
/// read is left out (logged once per chain).
fn scanout_overlays(
    primary: &PlaneInfo,
    overlays: &[PlaneInfo],
    blend_mode: impl Fn(control::plane::Handle) -> io::Result<Option<String>>,
) -> Vec<PlaneInfo> {
    let primary_z = primary.zpos.unwrap_or_default();
    overlays
        .iter()
        .filter(|plane| {
            let above = plane.zpos.unwrap_or_default() >= primary_z;
            if !above {
                tracing::info!(
                    plane = ?plane.handle,
                    zpos = plane.zpos,
                    primary_zpos = primary.zpos,
                    "an overlay plane below the primary plane (an underlay) is not used"
                );
            }
            above
        })
        .filter(|plane| match blend_mode(plane.handle) {
            Ok(mode) if blends_premultiplied(mode.as_deref()) => true,
            Ok(mode) => {
                tracing::info!(
                    plane = ?plane.handle,
                    mode,
                    "an overlay plane that does not blend premultiplied is not used"
                );
                false
            }
            Err(e) => {
                tracing::warn!(
                    plane = ?plane.handle,
                    %e,
                    "the pixel blend mode of an overlay plane cannot be read; the plane is not used"
                );
                false
            }
        })
        .cloned()
        .collect()
}

/// The flags of the GBM buffers of a chain's swapchain (and of a prepared first buffer: the
/// same flags, so that [`PreparedFirst`] hands out a buffer as the chain would allocate it).
pub(crate) const SCANOUT_BUFFERS: GbmBufferFlags =
    GbmBufferFlags::RENDERING.union(GbmBufferFlags::SCANOUT);

/// The mode source of a chain made before any `Output` follows `surface`'s mode: the mode,
/// untransformed, at scale 1.
fn surface_mode(surface: &DrmSurface) -> OutputModeSource {
    let (w, h) = surface.pending_mode().size();
    OutputModeSource::Static {
        size: (i32::from(w), i32::from(h)).into(),
        scale: 1.0.into(),
        transform: Transform::Normal,
    }
}

/// Smithay's frame flags for a frame's [`PlaneFlags`]: each plane the flags allow, and never
/// `ALLOW_PRIMARY_PLANE_SCANOUT_ANY` (a client buffer on the primary plane has the
/// swapchain's format; m5a-plan 3 の 2).
fn frame_flags(flags: PlaneFlags) -> FrameFlags {
    let PlaneFlags {
        primary,
        overlay,
        cursor,
        skip_cursor_only_updates,
    } = flags;
    [
        (primary, FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT),
        (overlay, FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT),
        (cursor, FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT),
        (
            skip_cursor_only_updates,
            FrameFlags::SKIP_CURSOR_ONLY_UPDATES,
        ),
    ]
    .into_iter()
    .filter(|(allowed, _)| *allowed)
    .fold(FrameFlags::empty(), |all, (_, flag)| all | flag)
}

/// How an element of a frame was shown, as Smithay's presentation state says it.
fn element_outcome(state: RenderElementPresentationState) -> ElementOutcome {
    match state {
        RenderElementPresentationState::ZeroCopy => ElementOutcome::ZeroCopy,
        RenderElementPresentationState::Rendering { reason } => {
            ElementOutcome::Rendering(reason.map(|reason| match reason {
                RenderingReason::FormatUnsupported => RenderingFallback::FormatUnsupported,
                RenderingReason::ScanoutFailed => RenderingFallback::ScanoutFailed,
            }))
        }
        RenderElementPresentationState::Skipped => ElementOutcome::Skipped,
    }
}

/// Where Smithay put the front-most visible `Kind::Cursor` element of a frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum CursorPlacement {
    CursorPlane,
    Overlay,
    /// Rendered into the primary plane's buffer.
    Primary,
}

/// The cursor's outcome: where its element went (`None`: the frame has no visible
/// `Kind::Cursor` element), in a frame that allowed the cursor plane or not. Smithay does not
/// say why the cursor plane failed (P1), so a cursor rendered though the plane was allowed is
/// [`NotTakenAt::Unknown`].
fn cursor_outcome(placement: Option<CursorPlacement>, allowed: bool) -> CursorOutcome {
    match placement {
        None => CursorOutcome::NotOffered,
        Some(CursorPlacement::CursorPlane) => CursorOutcome::OnPlane,
        Some(CursorPlacement::Overlay) => CursorOutcome::OnOverlay,
        Some(CursorPlacement::Primary) if allowed => CursorOutcome::NotTaken(NotTakenAt::Unknown),
        Some(CursorPlacement::Primary) => CursorOutcome::Composited,
    }
}

/// What the planes of `frame`, drawn from `elements` with `flags`, took (m5a-tables 3.1).
fn plane_outcome<R, E, B, F>(
    r: &mut R,
    frame: &RenderFrameResult<'_, B, F, E>,
    elements: &[E],
    flags: PlaneFlags,
) -> Result<PlaneOutcome, ScanoutError>
where
    R: PresentRenderer,
    E: RenderElement<R>,
    B: smithay::backend::allocator::Buffer,
    F: smithay::backend::drm::Framebuffer,
{
    let primary = match &frame.primary_element {
        PrimaryPlaneElement::Swapchain(_) => PrimaryOutcome::Composited,
        PrimaryPlaneElement::Element(element) => PrimaryOutcome::Scanout(scanned_out(r, *element)?),
    };
    let overlays = frame
        .overlay_elements
        .iter()
        .map(|element| scanned_out(r, *element))
        .collect::<Result<Vec<_>, _>>()?;
    let placement = elements
        .iter()
        .find(|e| e.kind() == Kind::Cursor && frame.states.element_was_presented(e.id().clone()))
        .map(|cursor| {
            let on = |e: &&E| e.id() == cursor.id();
            if frame.cursor_element.as_ref().is_some_and(on) {
                CursorPlacement::CursorPlane
            } else if frame.overlay_elements.iter().any(on) {
                CursorPlacement::Overlay
            } else {
                CursorPlacement::Primary
            }
        });
    Ok(PlaneOutcome {
        primary,
        overlays,
        cursor: cursor_outcome(placement, flags.cursor),
        elements: frame
            .states
            .states
            .iter()
            .map(|(id, state)| (id.clone(), element_outcome(state.presentation_state)))
            .collect(),
        allowed: flags,
    })
}

/// The client buffer of `element`, which a plane scans out: Smithay scans out only elements
/// whose storage is a Wayland buffer.
fn scanned_out<R, E>(r: &mut R, element: &E) -> Result<ScannedOut, ScanoutError>
where
    R: PresentRenderer,
    E: RenderElement<R>,
{
    match element.underlying_storage(r) {
        Some(UnderlyingStorage::Wayland(buffer)) => Ok(ScannedOut {
            id: element.id().clone(),
            buffer: buffer.clone(),
        }),
        _ => Err(ScanoutError::Kms(
            "a plane scans out an element without a client buffer".into(),
        )),
    }
}

/// What a chain needs for the planes besides the primary one: the cursor plane's size (for
/// the cursor's buffers) and the node of the client dmabufs it may scan out.
struct ChainPlanes {
    cursor_size: Size<u32, BufferCoords>,
    render_node: Option<DrmNode>,
}

fn accepted_submission(submitted: Option<FrameSubmission>) -> Result<(Queued, bool), ScanoutError> {
    let path = submitted.ok_or(ScanoutError::FlipPending)?;
    Ok((
        Queued {
            modeset: path == FrameSubmission::Modeset,
        },
        path == FrameSubmission::AsyncPageFlip,
    ))
}

impl ScanoutChain for KmsScanout {
    fn draw<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        flags: PlaneFlags,
    ) -> Result<DrawnFrame, ScanoutError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        self.apply_format_preference();
        let mut options = frame_flags(flags);
        // Smithay applies ANY to the whole frame. Restrict it to a single
        // non-cursor element whose exact layout the primary plane can use.
        if flags.primary
            && self.depth() == ScanoutDepth::Bits8
            && let Some(slot) = self.swapchain_format
        {
            let mut scene = elements.iter().filter(|e| e.kind() != Kind::Cursor);
            if let Some(element) = scene.next()
                && scene.next().is_none()
                && let Some(UnderlyingStorage::Wayland(buffer)) = element.underlying_storage(r)
                && let Ok(dmabuf) = get_dmabuf(buffer)
                && super::nvidia_primary_pair(slot, dmabuf.format())
                && self
                    .compositor
                    .surface()
                    .plane_info()
                    .formats
                    .contains(&primary_framebuffer_format(dmabuf.format()))
            {
                options |= FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY;
            }
        }
        let frame = self
            .compositor
            .render_frame(r, elements, CLEAR, options)
            .map_err(|e| match e {
                RenderFrameError::PrepareFrame(e) => {
                    frame_error(e, || is_master(self.compositor.surface()))
                }
                RenderFrameError::RenderFrame(e) => ScanoutError::Render(Box::new(e)),
            });
        let frame = match frame {
            Ok(frame) => frame,
            Err(error) => {
                let failure = Err(error);
                self.trial.probed = true;
                self.finish_trial(&failure);
                return failure;
            }
        };
        let planes = plane_outcome(r, &frame, elements, flags)?;
        self.trial.probed = false;
        let (rendered, sync) = match &frame.primary_element {
            PrimaryPlaneElement::Swapchain(primary) => {
                let format = primary.buffer().format();
                self.log_buffer(format);
                self.swapchain_format = Some(format);
                let point = R::completion_point(&primary.sync);
                let rendered = point.is_some() && point > self.last_rendered;
                if rendered {
                    self.last_rendered = point;
                    self.trial.probed = true;
                }
                (rendered, primary.sync.clone())
            }
            PrimaryPlaneElement::Element(_) => {
                self.swapchain_format = match &planes.primary {
                    PrimaryOutcome::Scanout(scanned) => get_dmabuf(&scanned.buffer)
                        .ok()
                        .map(|dmabuf| primary_framebuffer_format(dmabuf.format())),
                    _ => None,
                };
                (false, SyncPoint::signaled())
            }
        };
        Ok(DrawnFrame {
            changed: !frame.is_empty,
            rendered,
            needs_sync: frame.needs_sync(),
            sync,
            planes,
        })
    }

    fn queue(&mut self) -> Result<Queued, ScanoutError> {
        KmsScanout::queue_with_async(self, false).map(|(queued, _)| queued)
    }

    fn supports_async_page_flip(&self) -> bool {
        self.compositor.surface().supports_atomic_async_page_flip()
    }

    fn prefer_async_formats(&mut self, enabled: bool) {
        if enabled != self.prefer_async {
            self.prefer_async = enabled;
            self.reselect_format = self.async_formats.is_some();
        }
    }

    fn primary_allows_async(&self) -> bool {
        self.async_formats.as_ref().is_none_or(|formats| {
            self.swapchain_format.is_some_and(|format| {
                let code = ScanoutFormat::framebuffer_code(
                    format.code,
                    &self.compositor.surface().plane_info().formats,
                );
                formats.contains(&Format { code, ..format })
            })
        })
    }

    fn queue_with_async(&mut self, request_async: bool) -> Result<(Queued, bool), ScanoutError> {
        KmsScanout::queue_with_async(self, request_async)
    }

    fn repeat_current(&mut self) -> Result<bool, ScanoutError> {
        let surface = self.compositor.surface();
        if surface.commit_pending() || surface.vrr_change_pending() {
            return Ok(false);
        }
        // Smithay includes the current ACTIVE and VRR_ENABLED even with no plane changes.
        surface
            .page_flip([], true)
            .map_err(|e| drm_error(e, || is_master(surface)))?;
        Ok(true)
    }

    fn flipped(&mut self) -> Result<bool, ScanoutError> {
        let flipped = self
            .compositor
            .frame_submitted()
            .map_err(|e| frame_error(e, || is_master(self.compositor.surface())))?;
        Ok(flipped.is_some())
    }

    fn forget_contents(&mut self) {
        self.compositor.reset_buffer_ages();
    }

    fn resume(&mut self) -> Result<(), ScanoutError> {
        self.compositor
            .reset_state()
            .map_err(|e| drm_error(e, || is_master(self.compositor.surface())))?;
        let surface = self.compositor.surface();
        self.hdr_cursor = hdr_cursors(&surface.planes().cursor, |handle| {
            pixel_blend_mode(surface, handle)
        });
        Ok(())
    }

    fn turn_off(&mut self) -> Result<(), ScanoutError> {
        self.compositor
            .clear()
            .map_err(|e| drm_error(e, || is_master(self.compositor.surface())))
    }

    fn abandon_flip(&mut self) -> Result<(), ScanoutError> {
        self.compositor
            .frame_submitted()
            .map(drop)
            .map_err(|e| frame_error(e, || is_master(self.compositor.surface())))
    }

    fn set_format(&mut self, depth: ScanoutDepth) -> Result<(), ScanoutError> {
        let preferred = self.async_formats.clone().filter(|_| self.prefer_async);
        let first = ScanoutFormat::of(depth, &self.render_formats).and_then(|format| {
            format.request_preferred(preferred.as_ref(), |choice| self.replace_swapchain(choice))
        });
        let result = match first {
            Err(e @ (ScanoutError::Kms(_) | ScanoutError::NoRenderFormat(_))) => {
                if let Some(alpha) = ScanoutFormat::alpha_fallback(depth, &self.render_formats) {
                    tracing::info!(
                        fourcc = %alpha.fourcc(),
                        error = %e,
                        "retrying scanout depth with alpha fourcc"
                    );
                    alpha.request_preferred(preferred.as_ref(), |choice| {
                        self.replace_swapchain(choice)
                    })
                } else {
                    Err(e)
                }
            }
            other => other,
        };
        result?;
        self.trial = FormatTrial::default();
        Ok(())
    }

    fn depth(&self) -> ScanoutDepth {
        ScanoutDepth::of(self.compositor.format())
    }

    fn swapchain_format(&self) -> Option<Format> {
        self.swapchain_format
    }

    fn hdr_cursor_verified(&self) -> bool {
        self.hdr_cursor
    }

    fn cursor_plane(&self) -> Option<koke_geom::Size<i32, koke_geom::OutputPhysical>> {
        self.cursor_plane
    }

    fn follow(&mut self, output: &Output) {
        self.compositor.set_output_mode_source(output.into());
        self.mode_source = Some(output.downgrade());
    }

    fn follows(&self, output: &Output) -> bool {
        self.mode_source
            .as_ref()
            .is_some_and(|source| source == output)
    }

    fn try_vrr(&mut self, on: bool) -> Result<VrrTry, ScanoutError> {
        let tried = self
            .compositor
            .try_vrr_without_modeset(on)
            .map_err(|e| frame_error(e, || is_master(self.compositor.surface())))?;
        Ok(match tried {
            SmithayVrrTry::Prepared => VrrTry::Prepared,
            SmithayVrrTry::Refused => VrrTry::Refused,
            SmithayVrrTry::Busy => VrrTry::Busy,
        })
    }

    fn next_vrr(&self) -> bool {
        self.compositor.vrr_enabled()
    }

    fn vrr_change_pending(&self) -> bool {
        self.compositor.surface().vrr_change_pending()
    }

    fn vrr_in_modeset(&mut self, on: bool) -> Result<ModesetVrr, ScanoutError> {
        if !self.compositor.surface().commit_pending() {
            return Ok(ModesetVrr::NoModeset);
        }
        match self.compositor.use_vrr(on) {
            Ok(()) => Ok(ModesetVrr::Set),
            Err(FrameError::DrmError(DrmError::TestFailed(_)))
                if is_master(self.compositor.surface()) =>
            {
                Ok(ModesetVrr::Refused)
            }
            Err(e) => Err(frame_error(e, || is_master(self.compositor.surface()))),
        }
    }
}

/// How a failure of Smithay's DRM compositor shows to the presenter: exhaustion as itself,
/// a DRM device failure as [`drm_error`], the rest as KMS errors.
fn frame_error<A, B, F>(e: FrameError<A, B, F>, still_master: impl FnOnce() -> bool) -> ScanoutError
where
    A: std::error::Error + Send + Sync + 'static,
    B: std::error::Error + Send + Sync + 'static,
    F: std::error::Error + Send + Sync + 'static,
{
    match e {
        FrameError::NoFreeSlotsError => ScanoutError::Exhausted,
        FrameError::DrmError(e) => drm_error(e, still_master),
        e => ScanoutError::Kms(Box::new(e)),
    }
}

/// How a failure of the DRM device shows to the presenter: a paused device and a refusal
/// for a lost DRM master as themselves, the rest as KMS errors.
///
/// Smithay runs an ALLOW_MODESET TEST_ONLY commit before each modeset and, when it fails,
/// returns `TestFailed` without the errno, also for an EACCES (`surface/atomic.rs:804-811`).
/// So only for `TestFailed` is `still_master` asked: a failed test while the fd is no longer
/// the master is a refusal for a lost master.
fn drm_error(e: DrmError, still_master: impl FnOnce() -> bool) -> ScanoutError {
    match e {
        DrmError::DeviceInactive => ScanoutError::Inactive,
        DrmError::Access(access) if lost_master(&access.source) => ScanoutError::NotMaster,
        DrmError::TestFailed(_) if !still_master() => ScanoutError::NotMaster,
        e => ScanoutError::Kms(Box::new(e)),
    }
}

/// EACCES or EPERM: the commit was refused because this process is not the DRM master.
fn lost_master(e: &io::Error) -> bool {
    matches!(Errno::from_io_error(e), Some(Errno::ACCESS | Errno::PERM))
}

/// Whether `fd` is still the DRM master, by AUTH_MAGIC: the kernel refuses it to any other
/// client (EACCES), and gives the master EINVAL for the token 0, which no client ever has, so
/// nothing changes. Only a refusal says the fd is not the master.
fn is_master(fd: impl AsFd) -> bool {
    !matches!(
        drm_ffi::auth::auth_magic_token(fd.as_fd(), 0),
        Err(e) if lost_master(&e)
    )
}

#[cfg(test)]
mod tests {
    use std::io;

    use rustix::io::Errno;
    use smithay::backend::drm::DrmError;
    use smithay::backend::drm::compositor::FrameError;
    use smithay::reexports::drm::control;

    use smithay::backend::drm::compositor::FrameFlags;
    use smithay::backend::renderer::element::{RenderElementPresentationState, RenderingReason};

    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::drm::PlaneInfo;

    use super::{
        CursorPlacement, blends_premultiplied, cursor_outcome, drm_error, element_outcome,
        frame_error, frame_flags, is_master, lost_master, scanout_overlays,
    };
    use crate::output::drm::ScanoutError;
    use crate::output::{CursorOutcome, ElementOutcome, NotTakenAt, PlaneFlags, RenderingFallback};

    type Error = FrameError<io::Error, io::Error, io::Error>;

    #[test]
    fn live_format_trial_rolls_back_on_first_real_refusal_only() {
        use super::FormatTrial;
        use crate::output::drm::{ScanoutDepth, ScanoutFormat};
        use smithay::backend::allocator::{Format, Fourcc, Modifier};
        let formats = [Format {
            code: Fourcc::Xrgb2101010,
            modifier: Modifier::Linear,
        }]
        .into_iter()
        .collect();
        let prior = ScanoutFormat::of(ScanoutDepth::Bits10, &formats).unwrap();
        let mut trial = FormatTrial::default();
        trial.begin(prior.clone());
        let failure = Err::<(), _>(ScanoutError::Kms("refusal".into()));
        // A direct scanout never exercises the replacement swapchain.
        trial.probed = false;
        assert_eq!(trial.finish(&Ok(())), None);
        assert_eq!(trial.finish(&failure), None);
        trial.probed = true;
        assert!(
            trial
                .finish(&Err::<(), _>(ScanoutError::Inactive))
                .is_none()
        );
        assert_eq!(trial.finish(&failure), Some(prior.clone()));
        assert_eq!(trial.finish(&failure), None);
        trial.begin(prior);
        trial.probed = true;
        assert_eq!(trial.finish(&Ok(())), None);
        assert_eq!(trial.finish(&failure), None);
    }

    #[test]
    fn queue_reports_only_the_accepted_submission() {
        use smithay::backend::drm::compositor::FrameSubmission::*;

        assert!(matches!(
            super::accepted_submission(None),
            Err(ScanoutError::FlipPending)
        ));
        for (path, modeset, asynchronous) in [
            (Modeset, true, false),
            (PageFlip, false, false),
            (AsyncPageFlip, false, true),
        ] {
            let (queued, accepted) = super::accepted_submission(Some(path)).unwrap();
            assert_eq!(queued.modeset, modeset);
            assert_eq!(accepted, asynchronous);
        }
    }

    /// m5a-plan 3 の 3 (D5): an overlay plane is offered client buffers only while it blends
    /// premultiplied, as composition does: in KMS's `Pre-multiplied` mode or without the
    /// property; `Coverage` and `None` (alpha ignored) would show a buffer with alpha
    /// otherwise.
    #[test]
    fn only_overlay_planes_that_blend_premultiplied_are_offered() {
        assert!(blends_premultiplied(None));
        assert!(blends_premultiplied(Some("Pre-multiplied")));
        assert!(!blends_premultiplied(Some("Coverage")));
        assert!(!blends_premultiplied(Some("None")));
    }

    #[test]
    fn deep_scanout_cursor_checks_every_assignable_plane() {
        use smithay::backend::allocator::{Format, Fourcc, Modifier};
        let mut plane = overlay(31, Some(2));
        let check = |planes: &[PlaneInfo]| super::hdr_cursors(planes, |_| Ok(None));
        assert!(!check(&[]));
        assert!(!check(std::slice::from_ref(&plane)));
        plane.formats = FormatSet::from_iter([Format {
            code: Fourcc::Argb8888,
            modifier: Modifier::Linear,
        }]);
        let planes = std::slice::from_ref(&plane);
        assert!(check(planes));
        assert!(!super::hdr_cursors(planes, |_| Ok(Some("Coverage".into()))));
        assert!(!super::hdr_cursors(planes, |_| Err(io::Error::other(
            "unreadable"
        ))));
        assert!(!check(&[plane, overlay(32, Some(3))]));
    }

    /// An overlay plane of `zpos`, by its handle `id`.
    fn overlay(id: u32, zpos: Option<i32>) -> PlaneInfo {
        PlaneInfo {
            handle: control::from_u32(id).expect("a handle"),
            type_: control::PlaneType::Overlay,
            zpos,
            formats: FormatSet::default(),
            size_hints: None,
        }
    }

    /// cp-m5a-3-review E1-2 (ADR-028 decision 6: no underlay): the chain offers client
    /// buffers to the overlay planes Smithay takes as overlays, those at or above the primary
    /// plane's zpos (Smithay compares `zpos.unwrap_or_default()`, below is an underlay), that
    /// blend premultiplied; not to one whose blend mode cannot be read.
    #[test]
    fn the_overlays_offered_are_above_the_primary_and_blend_premultiplied() {
        let primary = PlaneInfo {
            type_: control::PlaneType::Primary,
            ..overlay(31, Some(1))
        };
        let overlays = [
            overlay(41, Some(0)),
            overlay(42, Some(1)),
            overlay(43, Some(2)),
            overlay(44, None),
            overlay(45, Some(3)),
            overlay(46, Some(4)),
            overlay(47, Some(5)),
        ];
        let blend = |plane: control::plane::Handle| match u32::from(plane) {
            45 => Ok(Some("Coverage".to_owned())),
            46 => Err(io::Error::from(Errno::INVAL)),
            47 => Ok(None),
            _ => Ok(Some("Pre-multiplied".to_owned())),
        };
        let ids = |planes: Vec<PlaneInfo>| -> Vec<u32> {
            planes.iter().map(|p| u32::from(p.handle)).collect()
        };

        assert_eq!(
            ids(scanout_overlays(&primary, &overlays, blend)),
            [42, 43, 47]
        );
        let primary_at_none = PlaneInfo {
            zpos: None,
            ..primary.clone()
        };
        let low = [
            overlay(41, Some(-1)),
            overlay(42, Some(0)),
            overlay(44, None),
        ];
        assert_eq!(
            ids(scanout_overlays(&primary_at_none, &low, blend)),
            [42, 44]
        );
    }

    /// The table of m5a-tables 1.2 (L0): every combination of the flags maps to Smithay's
    /// flag of each plane it allows, and to no other; a client buffer on the primary plane is
    /// never of another format than the swapchain's.
    #[test]
    fn plane_flags_map_to_smithays_frame_flags() {
        for bits in 0..16_u8 {
            let flags = PlaneFlags {
                primary: bits & 1 != 0,
                overlay: bits & 2 != 0,
                cursor: bits & 4 != 0,
                skip_cursor_only_updates: bits & 8 != 0,
            };
            let mut expected = FrameFlags::empty();
            for (allowed, flag) in [
                (flags.primary, FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT),
                (flags.overlay, FrameFlags::ALLOW_OVERLAY_PLANE_SCANOUT),
                (flags.cursor, FrameFlags::ALLOW_CURSOR_PLANE_SCANOUT),
                (
                    flags.skip_cursor_only_updates,
                    FrameFlags::SKIP_CURSOR_ONLY_UPDATES,
                ),
            ] {
                if allowed {
                    expected |= flag;
                }
            }

            let mapped = frame_flags(flags);

            assert_eq!(mapped, expected, "{flags:?}");
            assert!(
                !mapped.contains(FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT_ANY),
                "{flags:?}"
            );
        }
        assert_eq!(frame_flags(PlaneFlags::COMPOSITE), FrameFlags::empty());
        assert_eq!(
            frame_flags(PlaneFlags {
                primary: true,
                overlay: true,
                cursor: true,
                skip_cursor_only_updates: false,
            }),
            FrameFlags::ALLOW_SCANOUT
        );
    }

    /// m5a-tables 3.1: Smithay's presentation state of each element, as kokeWM names it.
    #[test]
    fn smithays_presentation_states_map_to_element_outcomes() {
        let table = [
            (
                RenderElementPresentationState::ZeroCopy,
                ElementOutcome::ZeroCopy,
            ),
            (
                RenderElementPresentationState::Rendering { reason: None },
                ElementOutcome::Rendering(None),
            ),
            (
                RenderElementPresentationState::Rendering {
                    reason: Some(RenderingReason::FormatUnsupported),
                },
                ElementOutcome::Rendering(Some(RenderingFallback::FormatUnsupported)),
            ),
            (
                RenderElementPresentationState::Rendering {
                    reason: Some(RenderingReason::ScanoutFailed),
                },
                ElementOutcome::Rendering(Some(RenderingFallback::ScanoutFailed)),
            ),
            (
                RenderElementPresentationState::Skipped,
                ElementOutcome::Skipped,
            ),
        ];

        for (state, outcome) in table {
            assert_eq!(element_outcome(state), outcome, "{state:?}");
        }
    }

    /// m5a-tables 3.1 and P1 (6 の 5): where the cursor's element went, in a frame that
    /// allowed the cursor plane or not. Smithay does not say why the plane failed.
    #[test]
    fn the_cursors_placement_is_its_outcome() {
        let table = [
            (None, false, CursorOutcome::NotOffered),
            (None, true, CursorOutcome::NotOffered),
            (
                Some(CursorPlacement::CursorPlane),
                true,
                CursorOutcome::OnPlane,
            ),
            (
                Some(CursorPlacement::Overlay),
                true,
                CursorOutcome::OnOverlay,
            ),
            (
                Some(CursorPlacement::Overlay),
                false,
                CursorOutcome::OnOverlay,
            ),
            (
                Some(CursorPlacement::Primary),
                true,
                CursorOutcome::NotTaken(NotTakenAt::Unknown),
            ),
            (
                Some(CursorPlacement::Primary),
                false,
                CursorOutcome::Composited,
            ),
        ];

        for (placement, allowed, outcome) in table {
            assert_eq!(
                cursor_outcome(placement, allowed),
                outcome,
                "{placement:?}, cursor plane allowed: {allowed}"
            );
        }
    }

    /// The master status for a mapping that must not ask for it: only a failed modeset
    /// test, which carries no errno, asks.
    fn not_asked() -> bool {
        panic!("the DRM master status was asked for an error that is not TestFailed")
    }

    #[test]
    fn frame_errors_map_to_scanout_errors() {
        assert!(matches!(
            frame_error(Error::NoFreeSlotsError, not_asked),
            ScanoutError::Exhausted
        ));
        assert!(matches!(
            frame_error(Error::DrmError(DrmError::DeviceInactive), not_asked),
            ScanoutError::Inactive
        ));
        assert!(matches!(
            frame_error(Error::EmptyFrame, not_asked),
            ScanoutError::Kms(_)
        ));
        assert!(matches!(
            frame_error(Error::DrmError(DrmError::DrmMasterFailed), not_asked),
            ScanoutError::Kms(_)
        ));
        assert!(matches!(
            frame_error(Error::Allocator(io::Error::other("x")), not_asked),
            ScanoutError::Kms(_)
        ));
        assert!(matches!(
            drm_error(DrmError::DeviceInactive, not_asked),
            ScanoutError::Inactive
        ));
    }

    #[test]
    fn a_failed_modeset_test_is_a_lost_master_only_while_the_fd_is_not_the_master() {
        let test_failed = || DrmError::TestFailed(control::from_u32(151).expect("a CRTC handle"));

        assert!(matches!(
            drm_error(test_failed(), || false),
            ScanoutError::NotMaster
        ));
        assert!(matches!(
            drm_error(test_failed(), || true),
            ScanoutError::Kms(_)
        ));
        assert!(matches!(
            frame_error(Error::DrmError(test_failed()), || false),
            ScanoutError::NotMaster
        ));
        assert!(matches!(
            frame_error(Error::DrmError(test_failed()), || true),
            ScanoutError::Kms(_)
        ));
    }

    #[test]
    fn lost_master_is_eacces_or_eperm() {
        let os = |errno: Errno| io::Error::from_raw_os_error(errno.raw_os_error());

        assert!(lost_master(&os(Errno::ACCESS)));
        assert!(lost_master(&os(Errno::PERM)));
        assert!(!lost_master(&os(Errno::BUSY)));
        assert!(!lost_master(&os(Errno::INVAL)));
        assert!(!lost_master(&io::Error::new(
            io::ErrorKind::PermissionDenied,
            "not from the kernel"
        )));
    }

    #[test]
    fn an_fd_that_does_not_refuse_auth_magic_counts_as_the_master() {
        // A pipe answers AUTH_MAGIC with ENOTTY, which is no refusal.
        let (read, _write) = rustix::pipe::pipe().expect("a pipe");

        assert!(is_master(&read));
    }
}

/// AUTH_MAGIC refused by a real DRM device, which only the GPU tests may open.
#[cfg(all(test, feature = "gpu-tests"))]
mod gpu_tests {
    use std::fs::File;

    use koke_gpu::testing::GpuTestEnv;
    use smithay::backend::drm::DrmNode;

    use super::is_master;

    #[test]
    fn a_render_node_refuses_auth_magic_so_it_is_not_the_master() {
        let env = GpuTestEnv::new("a_render_node_refuses_auth_magic_so_it_is_not_the_master");
        let path = DrmNode::from_dev_id(env.device().info().render_node.as_dev())
            .expect("the test device's render node")
            .dev_path()
            .expect("the render node's device path");
        // A render node never becomes the DRM master: the kernel refuses AUTH_MAGIC with
        // EACCES before it looks at the token (drm_ioctl_permit).
        let node = File::options()
            .read(true)
            .write(true)
            .open(&path)
            .expect("open the render node");

        assert!(!is_master(&node));
        drop(node);
        env.finish();
    }
}

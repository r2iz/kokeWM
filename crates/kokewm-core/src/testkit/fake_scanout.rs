// SPDX-License-Identifier: GPL-3.0-or-later
//! A scanout chain without KMS: Smithay's swapchain on any dmabuf allocator, flipped when
//! the test says so, behaving as `DrmCompositor` does.
//!
//! Where it copies Smithay (`backend/drm/compositor/mod.rs` of the pinned revision):
//! - `draw` first drops a frame drawn earlier and not queued (`:1708`), draws into the next
//!   swapchain slot at its age with an `OutputDamageTracker` of the output, and on a render
//!   failure forgets every buffer (`:2343`). Until a frame is queued after the start or a
//!   `resume` (Smithay's `reset_pending`), while the next commit is a modeset, and while a
//!   VRR value prepared without a modeset waits for a flip (patch 13's `crtc_change`), a
//!   frame without damage is not empty: it shows the frame on screen again, or with nothing
//!   on screen the buffer just acquired, with no fence (`:1713`, `:2318-2324`,
//!   `PreparedFrame::is_empty`).
//! - `needs_sync` is `!fencing || !sync.is_exportable()` (`frame_result.rs:60-66`).
//! - `queue` marks the slot submitted, then commits; a failed commit drops the frame and
//!   leaves nothing pending (`:2451-2468`, `:2541-2566`). An inactive device refuses before
//!   taking the frame (`:2442`). The commit is a modeset while the shared [`DeviceState`]
//!   has the CRTC off (Smithay's `commit_pending`: opening the device, an activation after
//!   a pause and a reset turn the outputs off); a commit that succeeds lights it.
//! - `resume` is `reset_state` (`:2534-2538`): Smithay reads the CRTC back from the kernel
//!   (`surface/atomic.rs:1002-1024`) and compares only active, mode, VRR and connectors
//!   (`:49-57`), so the next commit is a modeset only while the device has the CRTC off
//!   (after the session's activation), and within the session a page flip. It sets
//!   `reset_pending`, which any queue that succeeds clears (Smithay clears it only when the
//!   flipped frame was Full, `:2577`: the two differ only for a `resume` between a draw and
//!   its queue, which `DrmPresenter` never makes, queueing in the present that drew).
//! - `flipped` makes the pending frame the one on screen and frees the slot shown before
//!   (`:2618-2628`); so does `abandon_flip`, the same Smithay call.
//! - A chain made on a fake KMS device's head ([`FakeScanout::on_crtc`]) holds the head's
//!   [`FakeCrtc`] and draws the mode it was made in until it [`follow`]s an `Output`
//!   (`DrmCompositor::set_output_mode_source`, `:2804`); dropping it turns the CRTC off.
//!
//! [`follow`]: ScanoutChain::follow
//! - `set_format` makes a swapchain of the buffers `KmsScanout` asks for
//!   ([`ScanoutFormat::of`]: the depth's opaque fourcc with the renderer's modifiers for it),
//!   on the same allocator, and allocates its first buffer, which Smithay tests in a
//!   TEST_ONLY commit. An inactive device refuses that test (`surface/atomic.rs:699-700`),
//!   and on any failure the old swapchain stays; it commits nothing (`:2780-2801`,
//!   `:1505-1580`). It asks once: `KmsScanout`'s second ask without the clear-color modifier
//!   ([`ScanoutFormat::request`]) is not modelled, so an injected failure fails the call.
//!
//! - The planes (ADR-028 decision 7): what a draw puts on a plane of its own comes from a
//!   table of what the fake CRTC's planes can take ([`FakePlanes`]; none at first) and the
//!   frame's [`PlaneFlags`], not from a copy of Smithay's assignment; a test makes a plane
//!   refuse what it would take in the next draw ([`FakeScanout::refuse_next`]) and makes
//!   elements invisible ([`FakeScanout::set_skipped`]). As Smithay does (`render_frame`,
//!   P1), the elements hidden from the output are cut first, the planes are assigned next,
//!   and the renderer draws the visible elements left, in the same draw, into the primary
//!   plane's buffer. An element is visible when it is on the output, not made invisible by
//!   the test, and not hidden by the opaque regions of the visible elements in front of it,
//!   one or several together; behind one whose opaque regions cover the output, none is
//!   (`:1873-1960`; CP-M5a-1 C2-3). The rules, front to back, over the visible elements:
//!   - the cursor plane takes the front-most visible `Kind::Cursor` element (`:3022-3451`);
//!     a refused cursor, or one the CRTC has no plane for, is not taken at the injected point
//!     (`Claim` without a plane). A chain told to copy the cursor as Smithay does
//!     ([`FakeScanout::copy_cursor_like_smithay`]) takes only a cursor that Smithay's fast
//!     path copies into the plane's buffer without a renderer of its own (kokeWM builds
//!     Smithay without `renderer_pixman`; `copy_element_to_cursor_bo`, `:4225`): at most the
//!     plane's size, upright and unscaled, its storage ARGB8888 memory or an ARGB8888 shm
//!     buffer, of the element's own size and with packed rows (a copy of another size, or
//!     of padded rows, would show wrong pixels, and a row longer than the plane buffer's
//!     would index past it: Smithay checks neither); another one is not taken at `Copy`;
//!   - the primary plane takes the last element left (the back-most visible one) when it
//!     has a client buffer and every element in front of it is on a plane, whatever its kind
//!     and size (`:1918-2018`, `:2950-3045`: Smithay reads the kind for the overlay and the
//!     cursor planes only, and the fake's clear color, as `KmsScanout`'s, is the opaque black
//!     of the CRTC's background around a smaller buffer); nothing visible is behind it, and
//!     the renderer draws nothing: the frame shows the client buffer, with a signaled sync
//!     and no fence to export (`:227-239`), and the next composited frame is drawn in full
//!     (`:2326-2335`). As Smithay's without `ALLOW_PRIMARY_PLANE_SCANOUT_ANY`
//!     (`:2993-3007`), it takes a client dmabuf only if the dmabuf's fourcc, made opaque, and
//!     modifier are the swapchain buffers' (it learns them from the first buffer it acquires:
//!     Smithay acquires one for each frame before it assigns the planes, `:1739-1747`), and
//!     else composites it without a reason; the fake's stand-ins that are no dmabuf are not
//!     compared. `swapchain_format` is that format once a draw learnt it (`KmsScanout` reads
//!     it from each frame's result: the buffer drawn into, or the client buffer the primary
//!     plane took), and a new swapchain's from `set_format` on;
//!   - an overlay plane takes a visible element with a client buffer, a
//!     `Kind::ScanoutCandidate` or a `Kind::Cursor` (`:3733`), that no element the renderer
//!     draws in front of it overlaps, while the CRTC has overlays left; also the last element
//!     left that the primary plane refused, as Smithay tries the cursor and overlay planes
//!     after it (`:2879-2937`; CP-M5a-1 C2-2);
//!   - a client buffer that is shm is taken by no primary or overlay plane (Smithay's
//!     exporter makes framebuffers of dmabufs only); the fake's other client buffers stand
//!     for dmabufs;
//!   - the renderer draws every other visible element; one a plane was tried for and
//!     refused has the first refusal's reason (the primary plane's before an overlay's).
//!
//!   The renderer draws those elements behind Smithay's own stand-ins of the elements on
//!   overlay planes (`OverlayPlaneElement`, which kokeWM's Smithay patch 17 exports;
//!   `render_frame`, `:2204-2248`): one for each such element with opaque regions, made as
//!   Smithay makes it and in front of the elements the renderer draws, so that the elements
//!   behind it are not drawn where it claims the output and what its draw does there is
//!   Smithay's. Its id is
//!   kept while the same element stays on that plane, and a plane left without an element
//!   forgets it (`OverlayPlaneElementIds`, `:886-927`, `:2160-2172`); the fake's planes are
//!   the overlays in the order the draw takes them, front to back (Smithay may keep an
//!   element on the plane it had where the fake moves it to another). A chain told to check
//!   the repair as kokeWM does ([`FakeScanout::check_repair_like_kokewm`], for a renderer that
//!   checks nothing itself, as the recording one) fails a frame it renders after its contents
//!   were forgotten (a new chain, `forget_contents`, a failed draw; until a frame is drawn)
//!   with `VkSmithayError::IncompleteSceneRepair` where the stand-ins leave pixels they claim
//!   undrawn: kokeWM's coverage check (`vk_smithay/coverage.rs:82-110`) of the stand-ins drawn
//!   alone in full, which is the frame's check there (the elements behind are not drawn
//!   there, and the clear is not). A frame that did not reach KMS forgets the contents too,
//!   where kokeWM's scene would still be known.
//!
//!   Each outcome records the flags its frame was drawn with (`PlaneOutcome::allowed`), and
//!   the chain's cursor plane shows images of the copy's size (or 256x256) at most
//!   (`ScanoutChain::cursor_plane`, while the CRTC has one). The outcome of each frame queued
//!   is kept ([`FakeScanout::queued_planes`]), so that a test sees what the planes of a frame
//!   showed after later frames were drawn.
//!
//!   The primary plane's damage tracker sees an element join or leave its elements, which
//!   moves every element behind it by one and draws each again in full
//!   (`damage/mod.rs:541-575`, the z-index of an instance). A frame whose planes changed and
//!   whose primary plane has no damage shows the frame on screen again, as a frame of planes
//!   only (Smithay's primary plane without damage keeps the previous frame's buffer and
//!   sync, `:2317-2324`): it is changed and not rendered, and the GPU is given no work. With
//!   [`PlaneFlags::skip_cursor_only_updates`], a frame whose only change is the cursor
//!   plane's place (its buffer the same) is no frame, unless the commit is due anyway (a
//!   reset, a modeset, a prepared VRR value: Smithay's `allow_partial_update` and
//!   `crtc_change`, `:2386-2404`); the plane keeps showing the cursor where it was. A
//!   frame holds the client buffers its planes scan out until a flip replaces it, as
//!   Smithay's frame state does. Each draw records its flags ([`FakeScanout::drawn_flags`]).
//! - VRR is Smithay's surface state with kokeWM's Smithay patch 13 (`surface/atomic.rs`): the
//!   CRTC's value as Smithay last committed or read it (`current`), the value the next commit
//!   writes (`pending`, `next_vrr`), and whether `pending` was prepared without a modeset.
//!   `try_vrr` (`try_vrr_without_modeset`) is busy while the next commit is a modeset,
//!   refused (changing nothing) where the test says KMS needs a modeset for VRR
//!   ([`FakeScanout::set_vrr_needs_modeset`]), else the next commit carries the value, also
//!   as a frame of its own when a draw after the try has nothing else to show; a queue that
//!   fails, a resume and `turn_off` put a value no commit carried back. `vrr_in_modeset`
//!   (`use_vrr`) sets `pending` only while the next commit is a modeset (which always takes
//!   it). A queue that succeeds writes `pending` to the shared [`DeviceState`] (Smithay
//!   writes VRR_ENABLED in every commit and page flip); `turn_off` clears `current` (Smithay's
//!   `State::clear`), and `resume` reads it back from the device. A test can make KMS refuse
//!   a prepared value together with a frame that changes what the CRTC shows
//!   ([`FakeScanout::refuse_vrr_with_changes`]; a frame that shows the one on screen again
//!   passes).
//!
//! Every call is recorded in the test's [`TtyJournal`] as it is made, also when it fails. A
//! test can make the next draw, queue, set_format, turn_off or resume fail ([`DrawFailure`],
//! [`CommitFailure`], [`FakeScanout::fail_next_resume`]).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::rc::Rc;

use koke_gpu::GpuError;
use koke_render::RenderError;
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::backend::allocator::format::{FormatSet, get_opaque};
use smithay::backend::allocator::{
    Allocator, Buffer as _, Format, Fourcc, Modifier, Slot, Swapchain,
};
use smithay::backend::drm::compositor::OverlayPlaneElement;
use smithay::backend::renderer::damage::{Error as DamageError, OutputDamageTracker};
use smithay::backend::renderer::element::{Id, Kind, RenderElement, UnderlyingStorage};
use smithay::backend::renderer::sync::SyncPoint;
use smithay::backend::renderer::utils::{Buffer, CommitCounter};
use smithay::backend::renderer::{Color32F, TextureFilter};
use smithay::output::{Output, OutputModeSource};
use smithay::render_elements;
use smithay::utils::{Physical, Point, Rectangle, Scale, Size, Transform};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm;
use smithay::wayland::single_pixel_buffer::get_single_pixel_buffer;

use super::fake_color_kms::dp2;
use super::fake_tty::FakeCrtc;
use super::tty_journal::{DeviceState, TtyEntry, TtyJournal};
use crate::output::drm::{
    DrawnFrame, Handed, Queued, ScanoutChain, ScanoutDepth, ScanoutError, ScanoutFormat,
};
use crate::output::vrr::{ModesetVrr, VrrTry};
use crate::output::{
    CursorOutcome, ElementOutcome, NotTakenAt, PlaneFlags, PlaneOutcome, PresentRenderer,
    PrimaryOutcome, RenderingFallback, ScannedOut,
};
use crate::testkit::recording::{RecordingFramebuffer, RecordingRenderer};
use crate::vk_smithay::VkSmithayError;
use crate::vk_smithay::coverage::SceneFrame;
use crate::vk_smithay::frame_ops::{TextureFilters, replay};

/// The color of pixels no element covers.
const CLEAR: Color32F = Color32F::new(0.0, 0.0, 0.0, 1.0);

/// The side of the largest cursor a fake cursor plane shows unless it copies the cursor as
/// Smithay does (A770's, `drm_info`).
const CURSOR_PLANE: i32 = 256;

/// A failure injected into the next [`ScanoutChain::draw`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DrawFailure {
    /// No scanout buffer is free (Smithay's `NoFreeSlotsError`).
    Exhausted,
    /// Rendering failed: every buffer is dropped, as Smithay drops them (`:2343`).
    Render,
    /// Rendering failed for want of fds (EMFILE in the error's chain, as a sync_file export
    /// that found no fd tells it): every buffer is dropped, as for [`DrawFailure::Render`].
    OutOfFds,
    /// Rendering failed because every submission slot of the GPU is in flight, as the damage
    /// tracker wraps the adapter's error: every buffer is dropped, as for
    /// [`DrawFailure::Render`].
    GpuBusy,
}

/// A failure injected into the next KMS commit of the chain: the commit of
/// [`ScanoutChain::queue`], the TEST_ONLY commit of [`ScanoutChain::set_format`], or the
/// blocking commit of [`ScanoutChain::turn_off`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommitFailure {
    /// KMS refused the commit for a lost DRM master: EACCES, or for a modeset a failed test while AUTH_MAGIC is refused (the session is going away).
    NotMaster,
    /// The device was paused.
    Inactive,
    /// Any other KMS failure.
    Kms,
    /// A KMS failure with this errno in its chain (an `io::Error` of the OS), as Smithay
    /// tells an ioctl's or an allocation's (EMFILE: the want of fds).
    Errno(rustix::io::Errno),
}

impl CommitFailure {
    /// The error KMS fails the commit with.
    fn error(self) -> ScanoutError {
        match self {
            Self::NotMaster => ScanoutError::NotMaster,
            Self::Inactive => ScanoutError::Inactive,
            Self::Kms => ScanoutError::Kms("injected commit failure".into()),
            Self::Errno(errno) => {
                ScanoutError::Kms(Box::new(io::Error::from_raw_os_error(errno.raw_os_error())))
            }
        }
    }
}

/// What the fake CRTC's planes besides the primary plane's swapchain buffer can take: the
/// fake's plane power table (ADR-028 decision 7). The default has none, so that every
/// element is composited whatever the flags.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct FakePlanes {
    /// The primary plane can show a client buffer.
    pub(crate) primary: bool,
    /// How many overlay planes the CRTC has.
    pub(crate) overlays: usize,
    /// The CRTC has a cursor plane.
    pub(crate) cursor: bool,
}

/// A plane that refuses, in the next draw, what the flags let it take and it could take
/// (m5a-tables 2.3, 3.1): the element is composited instead.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum PlaneRefusal {
    /// The primary plane refuses the client buffer, for `reason`.
    Primary(RenderingFallback),
    /// Every overlay plane refuses every client buffer, for `reason`.
    Overlay(RenderingFallback),
    /// The cursor plane fails to take the cursor at this point.
    Cursor(NotTakenAt),
}

/// A frame of the fake CRTC: its buffer and the fence of its drawing, and what its other
/// planes show.
#[derive(Debug)]
struct ScanoutFrame {
    /// The swapchain buffer the primary plane shows; `None` for a client buffer scanned out.
    slot: Option<Rc<Slot<Dmabuf>>>,
    sync: SyncPoint,
    /// Whether the renderer drew it, so that queueing it submits its slot (false: the frame
    /// on screen shown again, or a frame of planes only).
    drawn: bool,
    /// Whether it changes what the CRTC shows (false: the frame on screen shown again).
    changes: bool,
    planes: ShownPlanes,
    /// What the draw that made it took, as its outcome told it.
    outcome: QueuedPlanes,
}

/// What the planes of a queued frame showed, as its draw's outcome told it, by element: the
/// element scanned out on the primary plane, those on overlay planes, the cursor, how each
/// element was shown, the elements the renderer drew (front to back; an element given twice
/// is there twice), and the flags it was drawn with. It holds no client buffer, so that
/// keeping it never keeps a buffer from its release.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct QueuedPlanes {
    pub(crate) primary: Option<Id>,
    pub(crate) overlays: Vec<Id>,
    pub(crate) cursor: CursorOutcome,
    pub(crate) elements: std::collections::HashMap<Id, ElementOutcome>,
    pub(crate) drawn: Vec<Id>,
    pub(crate) allowed: PlaneFlags,
}

impl QueuedPlanes {
    fn of(assigned: &Assignment) -> Self {
        let outcome = &assigned.outcome;
        Self {
            primary: match &outcome.primary {
                PrimaryOutcome::Composited => None,
                PrimaryOutcome::Scanout(scanned) => Some(scanned.id.clone()),
            },
            overlays: outcome.overlays.iter().map(|s| s.id.clone()).collect(),
            cursor: outcome.cursor,
            elements: outcome.elements.clone(),
            drawn: assigned.drawn.clone(),
            allowed: outcome.allowed,
        }
    }
}

/// The elements a frame shows on planes of their own, and the client buffers they scan out
/// (held while the frame lives, as Smithay's frame state holds them).
#[derive(Clone, Debug, Default)]
struct ShownPlanes {
    primary: Option<ShownElement>,
    overlays: Vec<ShownElement>,
    cursor: Option<ShownElement>,
    /// What the cursor plane's buffer holds, on a chain that copies the cursor.
    cursor_copy: Option<CursorCopy>,
    scanned_out: Vec<ScannedOut>,
}

impl ShownPlanes {
    /// Whether the planes show what `other`'s do but for the cursor, which moved with the
    /// same buffer (same element and commit, same size).
    fn moves_only_the_cursor(&self, other: &Self) -> bool {
        let moved = match (&self.cursor, &other.cursor) {
            (Some(now), Some(then)) => {
                now.id == then.id
                    && now.commit == then.commit
                    && now.geometry.size == then.geometry.size
                    && now.geometry.loc != then.geometry.loc
            }
            _ => false,
        };
        moved && self.primary == other.primary && self.overlays == other.overlays
    }

    /// Whether the planes show something else than `other`'s.
    fn differ(&self, other: Option<&Self>) -> bool {
        let empty = Self::default();
        let other = other.unwrap_or(&empty);
        self.primary != other.primary
            || self.overlays != other.overlays
            || self.cursor != other.cursor
    }
}

/// What the cursor plane's buffer was copied from.
#[derive(Clone, Debug)]
enum CursorCopy {
    /// These pixels in memory.
    Memory(Rc<[u8]>),
    /// A client's shm buffer, whose pixels the fake does not read.
    Shm,
}

/// An element on a plane of its own, as Smithay compares it with the previous frame's: a new
/// id or commit is a new buffer for the plane, a new place moves the plane (`:3149-3191`).
#[derive(Clone, Debug, PartialEq)]
struct ShownElement {
    id: Id,
    commit: CommitCounter,
    geometry: Rectangle<i32, Physical>,
}

impl ShownElement {
    fn of<R: PresentRenderer, E: RenderElement<R>>(element: &E, scale: Scale<f64>) -> Self {
        Self {
            id: element.id().clone(),
            commit: element.current_commit(),
            geometry: element.geometry(scale),
        }
    }
}

/// The scanout buffers of a fake CRTC.
#[derive(Debug)]
pub(crate) struct FakeScanout<A: Allocator<Buffer = Dmabuf>> {
    /// Shared with `swapchain`, for the swapchain of the next `set_format`.
    allocator: Rc<RefCell<A>>,
    swapchain: Swapchain<Rc<RefCell<A>>>,
    /// The formats the renderer draws, for the swapchain of the next `set_format`.
    render_formats: FormatSet,
    damage: OutputDamageTracker,
    journal: TtyJournal,
    fencing: bool,
    device: DeviceState,
    /// The CRTC it scans out on (whether the kernel has it lit is the device's).
    crtc: u32,
    /// The fake KMS device's hold on the CRTC, for a chain made on a head.
    _held: Option<FakeCrtc>,
    /// A draw without damage still gives a frame to queue, until one is queued (Smithay's
    /// `reset_pending`: set at the start and by `resume`).
    reset_pending: bool,
    fail_next_draw: Option<DrawFailure>,
    /// Every draw fails so, after `fail_next_draw`'s ([`FakeScanout::fail_draws`]).
    fail_draws: Option<DrawFailure>,
    async_capable: bool,
    async_formats: Option<FormatSet>,
    reject_async: bool,
    fail_next_queue: Option<CommitFailure>,
    /// The `queue`s after `fail_next_queue`'s fail so, one each ([`FakeScanout::fail_queues`]).
    fail_queues: VecDeque<CommitFailure>,
    fail_next_set_format: Option<CommitFailure>,
    /// The `set_format`s after `fail_next_set_format`'s, one each: fail so, or not (`None`)
    /// ([`FakeScanout::script_set_formats`]).
    set_format_script: VecDeque<Option<CommitFailure>>,
    fail_next_turn_off: Option<CommitFailure>,
    fail_resumes: u32,
    planes: FakePlanes,
    /// The cursor plane takes only what Smithay's fast path copies, at most this size.
    cursor_copy: Option<Size<i32, Physical>>,
    /// The id of the stand-in of each overlay plane's element, with that element's id
    /// (Smithay's `OverlayPlaneElementIds`): kept while the same element stays on the plane.
    stand_in_ids: Vec<(Id, Id)>,
    /// A frame drawn into forgotten contents fails where the stand-ins leave pixels they
    /// claim undrawn ([`Self::check_repair_like_kokewm`]).
    check_repair: bool,
    /// The contents were forgotten (a new chain, `forget_contents`, a failed draw) and no
    /// frame was drawn since.
    contents_forgotten: bool,
    /// What the planes refuse in the next draw.
    refusals: Vec<PlaneRefusal>,
    /// The elements no draw shows (as if occluded).
    skipped: Vec<Id>,
    /// The flags of each draw so far.
    drawn_flags: Vec<PlaneFlags>,
    /// Drawn and not queued yet.
    next: Option<ScanoutFrame>,
    /// Queued; its flip has not happened yet.
    pending: Option<ScanoutFrame>,
    /// On screen.
    current: Option<ScanoutFrame>,
    queued: Vec<Queued>,
    /// What the planes of each frame queued so far showed (parallel to `queued`).
    queued_planes: Vec<QueuedPlanes>,
    vrr: FakeVrr,
    /// The format and modifier of the swapchain's buffers, known once one was acquired
    /// ([`ScanoutChain::swapchain_format`]).
    slot_format: Option<Format>,
    /// The hand-over of a prepared first buffer ([`test_first_buffer`]), until the first
    /// frame drawn into the swapchain checks it.
    ///
    /// [`test_first_buffer`]: Self::test_first_buffer
    first: Option<Handed>,
}

impl<A: Allocator<Buffer = Dmabuf>> FakeScanout<A> {
    #[cfg(test)]
    pub(crate) fn set_async_capable(&mut self, capable: bool) {
        self.async_capable = capable;
    }

    pub(crate) fn set_async_formats(&mut self, formats: FormatSet) {
        self.async_formats = Some(formats);
    }

    #[cfg(test)]
    pub(crate) fn reject_next_async(&mut self) {
        self.reject_async = true;
    }

    /// A chain on DP-2's CRTC following `output`, with 8-bit buffers from `allocator` of the
    /// format [`ScanoutFormat::of`] picks from `render_formats` (the primary plane of the
    /// fake takes every format), recording its calls in `journal`. It supports fencing; it
    /// is usable while `device` is active, and its commits are modesets while `device` has
    /// its CRTC off (the device state the KMS fake sets on pause and activation; a new one
    /// has the CRTC off, so the first commit is a modeset).
    ///
    /// # Panics
    /// If `render_formats` has no XRGB8888.
    pub(crate) fn new(
        output: &Output,
        allocator: A,
        render_formats: FormatSet,
        journal: TtyJournal,
        device: DeviceState,
    ) -> Self {
        let damage = OutputDamageTracker::from_output(output);
        Self::on_damage(
            damage,
            dp2::CRTC,
            allocator,
            render_formats,
            journal,
            device,
        )
    }

    /// The chain of a fake KMS device's head, holding its `crtc`: as [`new`](Self::new), but
    /// drawing `mode` (untransformed, at scale 1) until it follows an output.
    ///
    /// # Panics
    /// If `render_formats` has no XRGB8888.
    pub(crate) fn on_crtc(
        crtc: FakeCrtc,
        mode: Size<i32, Physical>,
        allocator: A,
        render_formats: FormatSet,
        journal: TtyJournal,
        device: DeviceState,
    ) -> Self {
        let damage = OutputDamageTracker::new(mode, 1.0, Transform::Normal);
        let mut chain = Self::on_damage(
            damage,
            crtc.crtc(),
            allocator,
            render_formats,
            journal,
            device,
        );
        chain._held = Some(crtc);
        chain
    }

    fn on_damage(
        damage: OutputDamageTracker,
        crtc: u32,
        allocator: A,
        render_formats: FormatSet,
        journal: TtyJournal,
        device: DeviceState,
    ) -> Self {
        let format = ScanoutFormat::of(ScanoutDepth::Bits8, &render_formats)
            .unwrap_or_else(|e| panic!("the fake scanout needs 8-bit buffers: {e}"));
        let allocator = Rc::new(RefCell::new(allocator));
        Self {
            swapchain: Swapchain::new(
                Rc::clone(&allocator),
                0,
                0,
                format.fourcc(),
                format.modifiers().to_vec(),
            ),
            allocator,
            render_formats,
            damage,
            journal,
            fencing: true,
            device,
            crtc,
            _held: None,
            reset_pending: true,
            fail_next_draw: None,
            fail_draws: None,
            async_capable: false,
            async_formats: None,
            reject_async: false,
            fail_next_queue: None,
            fail_queues: VecDeque::new(),
            fail_next_set_format: None,
            set_format_script: VecDeque::new(),
            fail_next_turn_off: None,
            fail_resumes: 0,
            planes: FakePlanes::default(),
            cursor_copy: None,
            stand_in_ids: Vec::new(),
            check_repair: false,
            contents_forgotten: true,
            refusals: Vec::new(),
            skipped: Vec::new(),
            drawn_flags: Vec::new(),
            next: None,
            pending: None,
            current: None,
            queued: Vec::new(),
            queued_planes: Vec::new(),
            vrr: FakeVrr::default(),
            slot_format: None,
            first: None,
        }
    }

    /// As Smithay's `with_format` (`compositor/mod.rs:1311`, `test_format` `:1466-1586`) and
    /// so `KmsScanout::from_prepared` make the chain of a prepared first buffer of `first`'s
    /// format: the swapchain asks for `first`'s fourcc and its one modifier, and its first
    /// buffer, at the mode's size, is acquired for the chain's TEST and let go, which a
    /// [`PreparedFirst`] allocator answers with its prepared buffer. `handed`, that
    /// allocator's hand-over, is checked at the first frame drawn into the swapchain
    /// (`Handed::check_first_frame`); [`ScanoutError::Kms`] if the TEST did not take it.
    ///
    /// [`PreparedFirst`]: crate::output::drm::PreparedFirst
    pub(crate) fn test_first_buffer(
        &mut self,
        first: Format,
        handed: Handed,
    ) -> Result<(), ScanoutError> {
        let (mode, _, _): (Size<i32, Physical>, Scale<f64>, Transform) = self
            .damage
            .mode()
            .try_into()
            .map_err(|e| ScanoutError::Render(Box::new(e)))?;
        let edge = |v: i32| u32::try_from(v).expect("an output mode is never negative");
        let mut swapchain = Swapchain::new(
            Rc::clone(&self.allocator),
            edge(mode.w),
            edge(mode.h),
            first.code,
            vec![first.modifier],
        );
        swapchain
            .acquire()
            .map_err(|e| ScanoutError::Kms(format!("allocating a scanout buffer: {e:?}").into()))?
            .ok_or(ScanoutError::Exhausted)?;
        if !handed.taken() {
            return Err(ScanoutError::Kms(
                "the TEST did not take the prepared first buffer".into(),
            ));
        }
        self.swapchain = swapchain;
        self.first = Some(handed);
        Ok(())
    }

    /// Whether KMS takes the frames' fences (Smithay's `supports_fencing`; true at first).
    pub(crate) fn set_fencing(&mut self, supported: bool) {
        self.fencing = supported;
    }

    /// Makes the shared device active or inactive: drawing and queueing on an inactive
    /// device fail with [`ScanoutError::Inactive`].
    pub(crate) fn set_active(&mut self, active: bool) {
        self.device.set_active(active);
    }

    /// The shared device turns every output off, as an activation after a pause or a reset
    /// does (`FakeKms` does it then): the next commit is a modeset.
    pub(crate) fn turn_outputs_off(&mut self) {
        self.device.turn_outputs_off();
    }

    /// Makes the next `draw` on the active device fail with `failure`, once it has dropped
    /// the frame drawn before and not queued, and before it renders anything.
    pub(crate) fn fail_next_draw(&mut self, failure: DrawFailure) {
        self.fail_next_draw = Some(failure);
    }

    /// From now on every `draw` on the active device fails with `failure` as
    /// [`Self::fail_next_draw`] fails the next one (after a failure injected so), until
    /// it is told `None`.
    pub(crate) fn fail_draws(&mut self, failure: Option<DrawFailure>) {
        self.fail_draws = failure;
    }

    /// Makes the next `queue` fail with `failure` once it has taken the drawn frame.
    pub(crate) fn fail_next_queue(&mut self, failure: CommitFailure) {
        self.fail_next_queue = Some(failure);
    }

    /// Makes the next `queue`s fail with `failures`, one each in order, as
    /// [`Self::fail_next_queue`] fails one (after a failure injected so).
    pub(crate) fn fail_queues(&mut self, failures: impl IntoIterator<Item = CommitFailure>) {
        self.fail_queues.extend(failures);
    }

    /// Makes the next `set_format` fail with `failure` once it has allocated the buffer it
    /// tests, as KMS refusing the TEST_ONLY commit. That call spends it also when it fails
    /// before (no render format, an inactive device), so it never fails a later call.
    pub(crate) fn fail_next_set_format(&mut self, failure: CommitFailure) {
        self.fail_next_set_format = Some(failure);
    }

    /// Scripts the next `set_format`s, one each in order (after a failure injected by
    /// [`Self::fail_next_set_format`]): `Some` fails it as that does, `None` lets it be.
    pub(crate) fn script_set_formats(
        &mut self,
        script: impl IntoIterator<Item = Option<CommitFailure>>,
    ) {
        self.set_format_script.extend(script);
    }

    /// Makes the next `turn_off` on the active device fail with `failure`, as KMS refusing
    /// Smithay's `clear` (its blocking commit): the CRTC stays lit, showing its frame.
    pub(crate) fn fail_next_turn_off(&mut self, failure: CommitFailure) {
        self.fail_next_turn_off = Some(failure);
    }

    /// Makes the next `resume` fail (as Smithay's `reset_state` fails), changing nothing but
    /// a VRR value no flip carried yet, which any resume drops.
    pub(crate) fn fail_next_resume(&mut self) {
        self.fail_next_resumes(1);
    }

    /// Makes the next `n` `resume`s fail as [`Self::fail_next_resume`] does the next one.
    pub(crate) fn fail_next_resumes(&mut self, n: u32) {
        self.fail_resumes = n;
    }

    /// From now on the CRTC's planes besides the primary plane's swapchain buffer can take
    /// what `planes` says.
    pub(crate) fn set_planes(&mut self, planes: FakePlanes) {
        self.planes = planes;
    }

    /// From now on the cursor plane takes only a cursor that Smithay copies into a buffer of
    /// at most `size` without a renderer of its own (the module documentation); another one
    /// is not taken at `Copy`.
    pub(crate) fn copy_cursor_like_smithay(&mut self, size: Size<i32, Physical>) {
        self.cursor_copy = Some(size);
    }

    /// From now on a frame rendered after the contents were forgotten fails where Smithay's
    /// stand-ins of the elements on overlay planes leave pixels they claim undrawn, as
    /// kokeWM's coverage check fails it (the module documentation): for a renderer that
    /// checks nothing itself.
    pub(crate) fn check_repair_like_kokewm(&mut self) {
        self.check_repair = true;
    }

    /// Makes a plane refuse, in the next draw only, what it would take.
    pub(crate) fn refuse_next(&mut self, refusal: PlaneRefusal) {
        self.refusals.push(refusal);
    }

    /// From now on the draws do not show the elements of `ids`, as if they were occluded:
    /// they are skipped.
    pub(crate) fn set_skipped(&mut self, ids: impl IntoIterator<Item = Id>) {
        self.skipped = ids.into_iter().collect();
    }

    /// The flags of each draw so far, oldest first.
    pub(crate) fn drawn_flags(&self) -> &[PlaneFlags] {
        &self.drawn_flags
    }

    /// Where the cursor plane shows the cursor in the frame on screen.
    pub(crate) fn on_screen_cursor(&self) -> Option<Rectangle<i32, Physical>> {
        self.current
            .as_ref()
            .and_then(|frame| frame.planes.cursor.as_ref())
            .map(|cursor| cursor.geometry)
    }

    /// The pixels the cursor plane shows in the frame on screen (premultiplied ARGB8888, rows
    /// top-down with no padding, of [`Self::on_screen_cursor`]'s size), on a chain that copies
    /// the cursor ([`Self::copy_cursor_like_smithay`]) from memory.
    pub(crate) fn on_screen_cursor_pixels(&self) -> Option<&[u8]> {
        match self.current.as_ref()?.planes.cursor_copy.as_ref()? {
            CursorCopy::Memory(pixels) => Some(pixels),
            CursorCopy::Shm => None,
        }
    }

    /// The client buffers the frame on screen scans out, the primary plane's first.
    pub(crate) fn on_screen_scanned_out(&self) -> Vec<ScannedOut> {
        self.current
            .as_ref()
            .map(|frame| frame.planes.scanned_out.clone())
            .unwrap_or_default()
    }

    /// The frames queued so far, oldest first.
    pub(crate) fn queued(&self) -> &[Queued] {
        &self.queued
    }

    /// What the planes of each frame queued so far showed, as its draw's outcome told it
    /// (oldest first, parallel to [`queued`](Self::queued)).
    pub(crate) fn queued_planes(&self) -> &[QueuedPlanes] {
        &self.queued_planes
    }

    /// Whether KMS refuses a VRR change without a modeset on this CRTC (false at first).
    pub(crate) fn set_vrr_needs_modeset(&mut self, needs: bool) {
        self.vrr.needs_modeset = needs;
    }

    /// The VRR_ENABLED each frame queued so far wrote, oldest first (parallel to
    /// [`queued`](Self::queued)).
    pub(crate) fn queued_vrr(&self) -> &[bool] {
        &self.vrr.queued
    }

    /// The CRTC's VRR_ENABLED as the last commit that succeeded left it.
    pub(crate) fn vrr_enabled(&self) -> bool {
        self.vrr.current
    }

    /// Whether KMS refuses a prepared VRR change in a frame that changes what the CRTC shows
    /// (a cursor moved, another buffer on a plane), as a kernel that checks the two together
    /// would (false at first; cp-m5a-p-review P3-1). The queue fails with
    /// [`ScanoutError::Kms`] and the value is put back; a frame that only shows the one on
    /// screen again carries it.
    pub(crate) fn refuse_vrr_with_changes(&mut self, refuse: bool) {
        self.vrr.refused_with_changes = refuse;
    }

    /// Whether a prepared VRR change still gives a draw without damage a frame of its own
    /// (true at first, as patch 13's `crtc_change`; false: as Smithay before it, for the
    /// presenter's fallback).
    pub(crate) fn give_vrr_frames(&mut self, give: bool) {
        self.vrr.no_frames_of_their_own = !give;
    }

    /// The buffer of the frame on screen, for tests that read it back or follow what it
    /// shows.
    #[cfg_attr(
        not(any(test, feature = "gpu-tests")),
        expect(dead_code, reason = "only tests read the screen")
    )]
    pub(crate) fn on_screen(&self) -> Option<Dmabuf> {
        self.current
            .as_ref()
            .and_then(|frame| frame.slot.as_deref())
            .map(|slot| Dmabuf::clone(slot))
    }

    /// The scanout format and the candidate modifiers, as `KmsScanout::format`.
    pub(crate) fn format(&self) -> (Fourcc, Vec<Modifier>) {
        (self.swapchain.format(), self.swapchain.modifiers().to_vec())
    }

    /// The draw step of [`ScanoutChain::draw`], with whether it drew the whole output (for
    /// the journal, which records every draw, failed or not).
    fn draw_frame<R, E>(
        &mut self,
        r: &mut R,
        elements: &[E],
        flags: PlaneFlags,
    ) -> Result<(DrawnFrame, bool), ScanoutError>
    where
        R: PresentRenderer,
        R::TextureId: Clone + 'static,
        R::Error: Send + Sync + 'static,
        E: RenderElement<R>,
    {
        if !self.device.is_active() {
            return Err(ScanoutError::Inactive);
        }
        self.next = None;
        let refusals = std::mem::take(&mut self.refusals);
        match self.fail_next_draw.take().or(self.fail_draws) {
            Some(DrawFailure::Exhausted) => return Err(ScanoutError::Exhausted),
            Some(DrawFailure::Render) => {
                self.swapchain.reset_buffers();
                self.contents_forgotten = true;
                return Err(ScanoutError::Render("injected render failure".into()));
            }
            Some(DrawFailure::OutOfFds) => {
                self.swapchain.reset_buffers();
                self.contents_forgotten = true;
                let emfile =
                    std::io::Error::from_raw_os_error(rustix::io::Errno::MFILE.raw_os_error());
                return Err(ScanoutError::Render(Box::new(emfile)));
            }
            Some(DrawFailure::GpuBusy) => {
                self.swapchain.reset_buffers();
                self.contents_forgotten = true;
                let busy = VkSmithayError::Render(RenderError::Gpu(GpuError::Busy));
                return Err(ScanoutError::Render(Box::new(DamageError::Rendering(busy))));
            }
            None => {}
        }
        let (mode, scale, transform): (Size<i32, Physical>, Scale<f64>, Transform) = self
            .damage
            .mode()
            .try_into()
            .map_err(|e| ScanoutError::Render(Box::new(e)))?;
        let output = Rectangle::from_size(transform.invert().transform_size(mode));
        let edge = |v: i32| u32::try_from(v).expect("an output mode is never negative");
        self.swapchain.resize(edge(mode.w), edge(mode.h));
        let swapchain = self.slot_format()?;
        let assigned = Assignment::of(
            r,
            elements,
            &AssignmentRules {
                flags,
                planes: self.planes,
                refusals: &refusals,
                skipped: &self.skipped,
                output,
                scale,
                cursor_copy: self.cursor_copy.filter(|_| transform == Transform::Normal),
                shown: (self.pending.as_ref().or(self.current.as_ref())).map(|frame| &frame.planes),
                swapchain,
            },
        );
        // As Smithay, a plane left without an element forgets its stand-in's id.
        self.stand_in_ids.truncate(assigned.overlaid.len());
        let queued_planes = QueuedPlanes::of(&assigned);
        let shown_planes = self.pending.as_ref().or(self.current.as_ref());
        let commit_due = self.reset_pending
            || !self.device.crtc_lit(self.crtc)
            || (self.vrr.change_pending() && !self.vrr.no_frames_of_their_own);
        // Smithay skips the cursor plane's update then, and with nothing else changed the
        // frame is empty; a frame drawn anyway (damage) moves the cursor.
        let cursor_move_skipped = flags.skip_cursor_only_updates
            && shown_planes
                .is_some_and(|shown| assigned.shown.moves_only_the_cursor(&shown.planes));
        let planes_changed = !cursor_move_skipped
            && assigned
                .shown
                .differ(shown_planes.map(|frame| &frame.planes));
        let due = commit_due || planes_changed;
        if assigned.outcome.primary != PrimaryOutcome::Composited {
            // As Smithay after a direct scan-out on the primary plane: the next composited
            // frame is drawn in full.
            self.swapchain.reset_buffer_ages();
            let changed = due;
            self.next = changed.then(|| ScanoutFrame {
                slot: None,
                sync: SyncPoint::signaled(),
                drawn: false,
                changes: planes_changed || self.current.is_none(),
                planes: assigned.shown,
                outcome: queued_planes,
            });
            let drawn = DrawnFrame {
                changed,
                rendered: false,
                needs_sync: false,
                sync: SyncPoint::signaled(),
                planes: assigned.outcome,
            };
            return Ok((drawn, false));
        }
        let stand_ins = self.stand_ins(elements, &assigned.overlaid, scale);
        if self.check_repair
            && self.contents_forgotten
            && !stand_ins_repair(&stand_ins, output.size)
        {
            self.swapchain.reset_buffers();
            return Err(ScanoutError::Render(Box::new(
                VkSmithayError::IncompleteSceneRepair,
            )));
        }
        let rendered: Vec<PrimaryElements<'_, R, E>> = stand_ins
            .into_iter()
            .map(PrimaryElements::StandIn)
            .chain(
                assigned
                    .rendered
                    .iter()
                    .map(|&i| PrimaryElements::Other(&elements[i])),
            )
            .collect();
        let slot = self
            .swapchain
            .acquire()
            .map_err(|e| ScanoutError::Kms(format!("allocating a scanout buffer: {e:?}").into()))?
            .ok_or(ScanoutError::Exhausted)?;
        let mut target = Dmabuf::clone(&slot);
        let mut fb = r
            .bind(&mut target)
            .map_err(|e| ScanoutError::Render(Box::new(e)))?;
        let result =
            match self
                .damage
                .render_output(r, &mut fb, slot.age().into(), &rendered, CLEAR)
            {
                Ok(result) => result,
                Err(e) => {
                    self.swapchain.reset_buffers();
                    self.contents_forgotten = true;
                    return Err(ScanoutError::Render(Box::new(e)));
                }
            };
        if result.damage.is_some() {
            self.contents_forgotten = false;
        }
        if let Some(first) = self.first.take() {
            first.check_first_frame();
        }
        let (next, full) = match result.damage {
            Some(damage) => {
                let full =
                    Rectangle::subtract_rects_many([output], damage.iter().copied()).is_empty();
                let frame = ScanoutFrame {
                    slot: Some(Rc::new(slot)),
                    sync: result.sync,
                    drawn: true,
                    changes: true,
                    planes: assigned.shown,
                    outcome: queued_planes,
                };
                (Some(frame), full)
            }
            None if due => {
                let shown = match &self.current {
                    Some(shown) => ScanoutFrame {
                        slot: shown.slot.clone(),
                        sync: shown.sync.clone(),
                        drawn: false,
                        changes: planes_changed,
                        planes: assigned.shown,
                        outcome: queued_planes,
                    },
                    None => ScanoutFrame {
                        slot: Some(Rc::new(slot)),
                        sync: SyncPoint::signaled(),
                        drawn: false,
                        changes: true,
                        planes: assigned.shown,
                        outcome: queued_planes,
                    },
                };
                (Some(shown), false)
            }
            None => (None, false),
        };
        let sync = next.as_ref().map(|f| f.sync.clone()).unwrap_or_default();
        let drawn = DrawnFrame {
            changed: next.is_some(),
            rendered: next.as_ref().is_some_and(|f| f.drawn),
            needs_sync: !self.fencing || !sync.is_exportable(),
            sync,
            planes: assigned.outcome,
        };
        self.next = next;
        Ok((drawn, full))
    }

    /// Smithay's stand-ins of `elements` on the overlay planes, `overlaid` (`render_frame`,
    /// `:2204-2240`): one for each with opaque regions, of the id its plane keeps for it.
    fn stand_ins<R, E>(
        &mut self,
        elements: &[E],
        overlaid: &[usize],
        scale: Scale<f64>,
    ) -> Vec<OverlayPlaneElement>
    where
        R: PresentRenderer,
        E: RenderElement<R>,
    {
        overlaid
            .iter()
            .enumerate()
            .filter_map(|(plane, &i)| {
                let element = &elements[i];
                let id = match self.stand_in_ids.get_mut(plane) {
                    Some((on_plane, id)) if on_plane == element.id() => id.clone(),
                    Some(kept) => {
                        *kept = (element.id().clone(), Id::new());
                        kept.1.clone()
                    }
                    None => {
                        let id = Id::new();
                        self.stand_in_ids.push((element.id().clone(), id.clone()));
                        id
                    }
                };
                OverlayPlaneElement::from_render_element(id, element, scale)
            })
            .collect()
    }

    /// The format and modifier of the swapchain's buffers: Smithay acquires a buffer for each
    /// frame before it assigns the planes (`:1739-1747`), and its primary plane compares a
    /// client buffer with it. The fake learns it from the first buffer it acquires.
    fn slot_format(&mut self) -> Result<Format, ScanoutError> {
        if let Some(format) = self.slot_format {
            return Ok(format);
        }
        let slot = self
            .swapchain
            .acquire()
            .map_err(|e| ScanoutError::Kms(format!("allocating a scanout buffer: {e:?}").into()))?
            .ok_or(ScanoutError::Exhausted)?;
        let format = slot.format();
        self.slot_format = Some(format);
        Ok(format)
    }
}

/// What the fake's planes may take in one draw.
struct AssignmentRules<'a> {
    flags: PlaneFlags,
    planes: FakePlanes,
    refusals: &'a [PlaneRefusal],
    skipped: &'a [Id],
    output: Rectangle<i32, Physical>,
    scale: Scale<f64>,
    cursor_copy: Option<Size<i32, Physical>>,
    /// What the planes show before the draw.
    shown: Option<&'a ShownPlanes>,
    /// The format and modifier of the swapchain's buffers.
    swapchain: Format,
}

impl AssignmentRules<'_> {
    /// What the cursor plane's buffer holds now, if that is `element` as it is: as Smithay
    /// does, it is not copied again.
    fn shown_copy_of(&self, element: &ShownElement) -> Option<CursorCopy> {
        let shown = self.shown?;
        let same = shown.cursor.as_ref().is_some_and(|then| {
            then.id == element.id
                && then.commit == element.commit
                && then.geometry.size == element.geometry.size
        });
        shown.cursor_copy.clone().filter(|_| same)
    }

    fn cursor_refusal(&self) -> Option<NotTakenAt> {
        self.refusals.iter().find_map(|refusal| match refusal {
            PlaneRefusal::Cursor(at) => Some(*at),
            PlaneRefusal::Primary(_) | PlaneRefusal::Overlay(_) => None,
        })
    }

    fn primary_refusal(&self) -> Option<RenderingFallback> {
        self.refusals.iter().find_map(|refusal| match refusal {
            PlaneRefusal::Primary(reason) => Some(*reason),
            PlaneRefusal::Overlay(_) | PlaneRefusal::Cursor(_) => None,
        })
    }

    fn overlay_refusal(&self) -> Option<RenderingFallback> {
        self.refusals.iter().find_map(|refusal| match refusal {
            PlaneRefusal::Overlay(reason) => Some(*reason),
            PlaneRefusal::Primary(_) | PlaneRefusal::Cursor(_) => None,
        })
    }
}

/// How one draw assigns its elements to the fake's planes (the rules of the module
/// documentation): what the planes show, the outcome, and the elements the renderer draws.
struct Assignment {
    shown: ShownPlanes,
    outcome: PlaneOutcome,
    /// The indices of the elements the renderer draws, front to back.
    rendered: Vec<usize>,
    /// Their ids.
    drawn: Vec<Id>,
    /// The indices of the elements on overlay planes, in the order the planes took them.
    overlaid: Vec<usize>,
}

impl Assignment {
    fn of<R, E>(r: &mut R, elements: &[E], rules: &AssignmentRules<'_>) -> Self
    where
        R: PresentRenderer,
        E: RenderElement<R>,
    {
        let visible = visible_elements(elements, rules);
        let mut this = Self {
            shown: ShownPlanes::default(),
            outcome: PlaneOutcome {
                allowed: rules.flags,
                ..PlaneOutcome::default()
            },
            rendered: Vec::new(),
            drawn: Vec::new(),
            overlaid: Vec::new(),
        };
        let cursor = elements
            .iter()
            .zip(&visible)
            .position(|(e, &visible)| visible && e.kind() == Kind::Cursor);
        let mut cursor_on_plane = None;
        if let Some(i) = cursor
            && rules.flags.cursor
        {
            let element = ShownElement::of(&elements[i], rules.scale);
            let copy = rules.cursor_copy.map(|plane| {
                rules
                    .shown_copy_of(&element)
                    .or_else(|| copy_into_cursor_buffer(r, &elements[i], rules.scale, plane))
            });
            match (rules.planes.cursor, rules.cursor_refusal()) {
                (true, None) if matches!(copy, Some(None)) => {
                    this.outcome.cursor = CursorOutcome::NotTaken(NotTakenAt::Copy);
                }
                (true, None) => {
                    cursor_on_plane = Some(i);
                    this.outcome.cursor = CursorOutcome::OnPlane;
                    this.shown.cursor = Some(element);
                    this.shown.cursor_copy = copy.flatten();
                }
                (true, Some(at)) => this.outcome.cursor = CursorOutcome::NotTaken(at),
                (false, _) => this.outcome.cursor = CursorOutcome::NotTaken(NotTakenAt::Claim),
            }
        } else if cursor.is_some() {
            this.outcome.cursor = CursorOutcome::Composited;
        }
        // Smithay tries the primary plane for the last element left (`:1999-2018`), whatever
        // its kind and size: the fake's clear color, as `KmsScanout`'s, is opaque black, which
        // the CRTC's background matches.
        let last_left = visible.iter().rposition(|&visible| visible);
        let mut drawn_in_front: Vec<Rectangle<i32, Physical>> = Vec::new();
        for (i, e) in elements.iter().enumerate() {
            let id = e.id().clone();
            if !visible[i] {
                this.outcome.elements.insert(id, ElementOutcome::Skipped);
                continue;
            }
            if cursor_on_plane == Some(i) {
                this.outcome.elements.insert(id, ElementOutcome::ZeroCopy);
                continue;
            }
            let geometry = e.geometry(rules.scale);
            let buffer = client_buffer(r, e);
            let scannable = buffer.as_ref().is_some_and(makes_framebuffer);
            let candidate = e.kind() == Kind::ScanoutCandidate && scannable;
            // The first refusal's reason: Smithay tries the cursor and overlay planes after a
            // primary plane that refused (`:2879-2937`).
            let mut tried = None;
            if last_left == Some(i)
                && scannable
                && rules.flags.primary
                && rules.planes.primary
                && drawn_in_front.is_empty()
                && buffer
                    .as_ref()
                    .is_none_or(|b| primary_takes_format(b, rules.swapchain))
            {
                match rules.primary_refusal() {
                    Some(reason) => tried = Some(reason),
                    None => {
                        let scanned = this.scan_out(e, buffer, rules.scale, Plane::Primary);
                        this.outcome.primary = PrimaryOutcome::Scanout(scanned);
                        continue;
                    }
                }
            }
            if (candidate || (e.kind() == Kind::Cursor && scannable))
                && rules.flags.overlay
                && this.shown.overlays.len() < rules.planes.overlays
                && !drawn_in_front.iter().any(|r| r.overlaps(geometry))
            {
                match rules.overlay_refusal() {
                    Some(reason) => tried = tried.or(Some(reason)),
                    None => {
                        this.overlaid.push(i);
                        let scanned = this.scan_out(e, buffer, rules.scale, Plane::Overlay);
                        if cursor == Some(i) {
                            this.outcome.cursor = CursorOutcome::OnOverlay;
                        }
                        this.outcome.overlays.push(scanned);
                        continue;
                    }
                }
            }
            this.drawn.push(id.clone());
            this.outcome
                .elements
                .insert(id, ElementOutcome::Rendering(tried));
            this.rendered.push(i);
            drawn_in_front.push(geometry);
        }
        this
    }

    /// Puts `e`, whose client buffer is `buffer`, on `plane`: it shows there and its buffer
    /// is held.
    fn scan_out<R, E>(
        &mut self,
        e: &E,
        buffer: Option<Buffer>,
        scale: Scale<f64>,
        plane: Plane,
    ) -> ScannedOut
    where
        R: PresentRenderer,
        E: RenderElement<R>,
    {
        let scanned = ScannedOut {
            id: e.id().clone(),
            buffer: buffer.expect("only an element with a client buffer is scanned out"),
        };
        let shown = ShownElement::of(e, scale);
        match plane {
            Plane::Primary => self.shown.primary = Some(shown),
            Plane::Overlay => self.shown.overlays.push(shown),
        }
        self.shown.scanned_out.push(scanned.clone());
        self.outcome
            .elements
            .insert(e.id().clone(), ElementOutcome::ZeroCopy);
        scanned
    }
}

/// Which of `elements` (front to back) are visible, as Smithay cuts them before it assigns
/// any plane (`render_frame`, `:1873-1960`): on the output, not made invisible by the test,
/// and not hidden by the opaque regions of the visible elements in front of it; behind one
/// whose opaque regions cover the output, none is.
fn visible_elements<R, E>(elements: &[E], rules: &AssignmentRules<'_>) -> Vec<bool>
where
    R: PresentRenderer,
    E: RenderElement<R>,
{
    let mut opaque_in_front: Vec<Rectangle<i32, Physical>> = Vec::new();
    let mut covered = false;
    elements
        .iter()
        .map(|e| {
            if covered || rules.skipped.contains(e.id()) {
                return false;
            }
            let geometry = e.geometry(rules.scale);
            let Some(on_output) = geometry.intersection(rules.output) else {
                return false;
            };
            if Rectangle::subtract_rects_many([on_output], opaque_in_front.iter().copied())
                .is_empty()
            {
                return false;
            }
            let opaque = opaque_on_output(e, geometry, rules);
            covered =
                Rectangle::subtract_rects_many([rules.output], opaque.iter().copied()).is_empty();
            opaque_in_front.extend(opaque);
            true
        })
        .collect()
}

/// The opaque regions of `e`, whose geometry is `geometry`, on the output.
fn opaque_on_output<R, E>(
    e: &E,
    geometry: Rectangle<i32, Physical>,
    rules: &AssignmentRules<'_>,
) -> Vec<Rectangle<i32, Physical>>
where
    R: PresentRenderer,
    E: RenderElement<R>,
{
    e.opaque_regions(rules.scale)
        .into_iter()
        .filter_map(|region| {
            Rectangle::new(region.loc + geometry.loc, region.size).intersection(rules.output)
        })
        .collect()
}

render_elements! {
    /// What the fake's primary plane renders: Smithay's stand-ins of the elements on overlay
    /// planes in front of the elements the renderer draws (`render_frame`, `:2242-2248`).
    PrimaryElements<'a, R, E>;
    StandIn=OverlayPlaneElement,
    Other=&'a E,
}

/// Whether `stand_ins`, drawn alone in full on an output of `size` through Smithay's damage
/// tracker, draw every pixel they claim: kokeWM's coverage check of a frame on an unknown
/// scene (`vk_smithay::coverage`) of what a recording renderer recorded. In a frame, the
/// elements behind them and the clear are not drawn where they claim the output (the
/// tracker cuts the opaque regions in front of each from its damage), so this is the
/// frame's check there.
fn stand_ins_repair(stand_ins: &[OverlayPlaneElement], size: Size<i32, Physical>) -> bool {
    if stand_ins.is_empty() {
        return true;
    }
    let mut renderer = RecordingRenderer::new();
    let mut tracker = OutputDamageTracker::new(size, 1.0, Transform::Normal);
    let mut target = RecordingFramebuffer::new((size.w, size.h).into());
    if tracker
        .render_output(&mut renderer, &mut target, 0, stand_ins, CLEAR)
        .is_err()
    {
        return false;
    }
    let Some(recorded) = renderer.take_frames().pop() else {
        return true;
    };
    let filters = TextureFilters {
        upscale: TextureFilter::Nearest,
        downscale: TextureFilter::Nearest,
    };
    let mut history = koke_render::history::SceneHistory::new();
    let scene = koke_geom::Size::new(size.w, size.h).expect("an output's size");
    let mut frame = SceneFrame::begin(&mut history, scene);
    for op in &replay(&recorded, filters, |_| ()) {
        frame.record(op);
    }
    frame.check().is_ok()
}

/// A plane a client buffer is scanned out on.
#[derive(Copy, Clone, Debug)]
enum Plane {
    Primary,
    Overlay,
}

/// What Smithay's fast path copies of `e` into a cursor plane's buffer of `plane` (ARGB8888,
/// `copy_element_to_cursor_bo`), if it does: `e` fits the plane, shows its source upright and
/// unscaled from its origin, and its storage is ARGB8888 memory or an ARGB8888 shm buffer of
/// its own size whose rows are packed (Smithay copies `stride` bytes a row, unchecked).
fn copy_into_cursor_buffer<R: PresentRenderer, E: RenderElement<R>>(
    r: &mut R,
    e: &E,
    scale: Scale<f64>,
    plane: Size<i32, Physical>,
) -> Option<CursorCopy> {
    let size = e.geometry(scale).size;
    let src = e.src();
    let upright = src.loc == Point::default()
        && src.size == (f64::from(size.w), f64::from(size.h)).into()
        && e.transform() == Transform::Normal;
    let fits = size.w <= plane.w && size.h <= plane.h;
    if !(upright && fits) {
        return None;
    }
    let own_size = |w: i32, h: i32| (w, h) == (size.w, size.h);
    match e.underlying_storage(r)? {
        UnderlyingStorage::Memory(memory) => {
            let argb = memory.format() == Fourcc::Argb8888;
            (argb && own_size(memory.size().w, memory.size().h))
                .then(|| CursorCopy::Memory(Rc::from(&memory[..])))
        }
        UnderlyingStorage::Wayland(buffer) => {
            let packed = shm::with_buffer_contents(buffer, |_, _, data| {
                shm::shm_format_to_fourcc(data.format) == Some(Fourcc::Argb8888)
                    && own_size(data.width, data.height)
                    && data.width.checked_mul(4) == Some(data.stride)
            });
            packed.unwrap_or(false).then_some(CursorCopy::Shm)
        }
    }
}

/// Whether the primary plane, its swapchain's buffers in `swapchain`, takes `buffer` as
/// Smithay's does without `ALLOW_PRIMARY_PLANE_SCANOUT_ANY` (`try_assign_primary_plane`,
/// `:2993-3007`): the framebuffer of a client dmabuf is made opaque (`allow_opaque_fallback`
/// for the primary plane), and its format must be the swapchain buffer's. A buffer that is no
/// dmabuf (the fake's stand-ins) is not compared.
fn primary_takes_format(buffer: &Buffer, swapchain: Format) -> bool {
    let Ok(dmabuf) = get_dmabuf(buffer) else {
        return true;
    };
    let Format { code, modifier } = dmabuf.format();
    Format {
        code: get_opaque(code).unwrap_or(code),
        modifier,
    } == swapchain
        || crate::output::drm::nvidia_primary_pair(swapchain, dmabuf.format())
}

/// Whether Smithay's exporter makes a framebuffer of the client buffer `buffer`, which any
/// plane but the cursor's needs: of a dmabuf with an explicit modifier only
/// (`exporter/gbm.rs`'s `can_add_framebuffer`, `framebuffer_from_wayland_buffer`); an shm
/// buffer, a single-pixel buffer, or a dmabuf of the implicit modifier (`INVALID`;
/// cp-m5a-3-review E1-3), is composited without a reason. The fake's other client buffers
/// stand for dmabufs.
fn makes_framebuffer(buffer: &Buffer) -> bool {
    !is_shm(buffer)
        && get_single_pixel_buffer(buffer).is_err()
        && get_dmabuf(buffer).map_or(true, |dmabuf| dmabuf.format().modifier != Modifier::Invalid)
}

/// Whether `buffer` is an shm buffer (the fake's other client buffers stand for dmabufs).
fn is_shm(buffer: &Buffer) -> bool {
    matches!(
        smithay::backend::renderer::buffer_type(buffer),
        Some(smithay::backend::renderer::BufferType::Shm)
    )
}

/// The client buffer of `e`, if its storage is one.
fn client_buffer<R: PresentRenderer, E: RenderElement<R>>(r: &mut R, e: &E) -> Option<Buffer> {
    match e.underlying_storage(r) {
        Some(UnderlyingStorage::Wayland(buffer)) => Some(buffer.clone()),
        _ => None,
    }
}

impl<A: Allocator<Buffer = Dmabuf>> ScanoutChain for FakeScanout<A> {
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
        self.drawn_flags.push(flags);
        let result = self.draw_frame(r, elements, flags);
        let full = matches!(result, Ok((_, true)));
        self.journal.record(TtyEntry::Draw { full });
        result.map(|(drawn, _)| drawn)
    }

    fn supports_async_page_flip(&self) -> bool {
        self.async_capable
    }

    fn primary_allows_async(&self) -> bool {
        self.async_formats
            .as_ref()
            .is_none_or(|set| self.slot_format.is_some_and(|format| set.contains(&format)))
    }

    fn queue_with_async(&mut self, request_async: bool) -> Result<(Queued, bool), ScanoutError> {
        let accepted = request_async
            && self.async_capable
            && self
                .current
                .as_ref()
                .zip(self.next.as_ref())
                .is_some_and(|(current, next)| {
                    current.planes.cursor == next.planes.cursor
                        && current.planes.overlays == next.planes.overlays
                        && (next.drawn || current.planes.primary != next.planes.primary)
                })
            && !std::mem::take(&mut self.reject_async);
        self.queue().map(|q| (q, accepted && !q.modeset))
    }

    /// # Panics
    /// If a flip is pending: `DrmPresenter` never queues then.
    fn queue(&mut self) -> Result<Queued, ScanoutError> {
        let queued = Queued {
            modeset: !self.device.crtc_lit(self.crtc),
        };
        self.journal.record(TtyEntry::Queue {
            modeset: queued.modeset,
        });
        assert!(self.pending.is_none(), "queue while a flip is pending");
        if !self.device.is_active() {
            return Err(ScanoutError::Inactive);
        }
        let frame = self
            .next
            .take()
            .ok_or_else(|| ScanoutError::Kms("no frame has been drawn (EmptyFrame)".into()))?;
        if frame.drawn
            && let Some(slot) = &frame.slot
        {
            self.swapchain.submitted(slot);
        }
        if let Some(failure) =
            (self.fail_next_queue.take()).or_else(|| self.fail_queues.pop_front())
        {
            self.vrr.settle(false);
            return Err(failure.error());
        }
        if self.vrr.refused_with_changes && self.vrr.change_pending() && frame.changes {
            self.vrr.settle(false);
            return Err(ScanoutError::Kms(
                "KMS refused the VRR change with the frame's changes (EINVAL)".into(),
            ));
        }
        self.queued_planes.push(frame.outcome.clone());
        self.pending = Some(frame);
        self.reset_pending = false;
        self.device.light_crtc(self.crtc);
        self.queued.push(queued);
        self.vrr.queued.push(self.vrr.pending);
        self.device.write_vrr(self.crtc, self.vrr.pending);
        self.vrr.committed();
        Ok(queued)
    }

    fn repeat_current(&mut self) -> Result<bool, ScanoutError> {
        if self.current.is_none() || self.pending.is_some() || !self.device.crtc_lit(self.crtc) {
            return Ok(false);
        }
        self.journal.record(TtyEntry::Queue { modeset: false });
        if let Some(failure) = self.fail_next_queue.take() {
            return Err(failure.error());
        }
        Ok(true)
    }

    fn flipped(&mut self) -> Result<bool, ScanoutError> {
        let Some(frame) = self.pending.take() else {
            return Ok(false);
        };
        self.current = Some(frame);
        self.journal.record(TtyEntry::Flip);
        Ok(true)
    }

    fn forget_contents(&mut self) {
        self.swapchain.reset_buffer_ages();
        self.contents_forgotten = true;
    }

    fn resume(&mut self) -> Result<(), ScanoutError> {
        self.journal.record(TtyEntry::ChainResume);
        self.vrr.settle(false);
        if self.fail_resumes > 0 {
            self.fail_resumes -= 1;
            return Err(ScanoutError::Kms("injected resume failure".into()));
        }
        self.vrr.current = self.device.vrr_enabled(self.crtc).unwrap_or(false);
        self.reset_pending = true;
        Ok(())
    }

    /// # Panics
    /// If a flip is pending: `DrmPresenter` never turns the CRTC off then.
    fn turn_off(&mut self) -> Result<(), ScanoutError> {
        self.journal.record(TtyEntry::TurnOff);
        assert!(self.pending.is_none(), "turn_off while a flip is pending");
        if !self.device.is_active() {
            return Err(ScanoutError::Inactive);
        }
        if let Some(failure) = self.fail_next_turn_off.take() {
            return Err(failure.error());
        }
        self.next = None;
        self.current = None;
        self.device.turn_crtc_off(self.crtc);
        self.vrr.settle(false);
        self.vrr.current = false;
        Ok(())
    }

    fn abandon_flip(&mut self) -> Result<(), ScanoutError> {
        self.journal.record(TtyEntry::AbandonFlip);
        if let Some(frame) = self.pending.take() {
            self.current = Some(frame);
        }
        Ok(())
    }

    fn set_format(&mut self, depth: ScanoutDepth) -> Result<(), ScanoutError> {
        self.journal.record(TtyEntry::SetFormat(depth));
        let injected = (self.fail_next_set_format.take())
            .or_else(|| self.set_format_script.pop_front().flatten());
        let format = ScanoutFormat::of(depth, &self.render_formats)
            .or_else(|err| ScanoutFormat::alpha_fallback(depth, &self.render_formats).ok_or(err))?;
        let (mode, _, _): (Size<i32, Physical>, Scale<f64>, Transform) = self
            .damage
            .mode()
            .try_into()
            .map_err(|e| ScanoutError::Kms(Box::new(e)))?;
        let edge = |v: i32| u32::try_from(v).expect("an output mode is never negative");
        let mut swapchain = Swapchain::new(
            Rc::clone(&self.allocator),
            edge(mode.w),
            edge(mode.h),
            format.fourcc(),
            format.modifiers().to_vec(),
        );
        let first = match swapchain.acquire() {
            Ok(Some(buf)) => buf.format(),
            Ok(None) => return Err(ScanoutError::Exhausted),
            Err(e) => {
                let Some(alpha) = ScanoutFormat::alpha_fallback(depth, &self.render_formats)
                    .filter(|alpha| alpha.fourcc() != format.fourcc())
                else {
                    return Err(ScanoutError::Kms(
                        format!("allocating a scanout buffer: {e:?}").into(),
                    ));
                };
                swapchain = Swapchain::new(
                    Rc::clone(&self.allocator),
                    edge(mode.w),
                    edge(mode.h),
                    alpha.fourcc(),
                    alpha.modifiers().to_vec(),
                );
                swapchain
                    .acquire()
                    .map_err(|e| {
                        ScanoutError::Kms(format!("allocating a scanout buffer: {e:?}").into())
                    })?
                    .ok_or(ScanoutError::Exhausted)?
                    .format()
            }
        };
        if !self.device.is_active() {
            return Err(ScanoutError::Inactive);
        }
        if let Some(failure) = injected {
            return Err(failure.error());
        }
        self.swapchain = swapchain;
        self.slot_format = Some(first);
        Ok(())
    }

    fn depth(&self) -> ScanoutDepth {
        ScanoutDepth::of(self.swapchain.format())
    }

    fn swapchain_format(&self) -> Option<Format> {
        self.slot_format
    }

    /// The size Smithay's copy takes ([`FakeScanout::copy_cursor_like_smithay`]), else
    /// [`CURSOR_PLANE`], while the CRTC has a cursor plane ([`FakePlanes::cursor`]).
    fn cursor_plane(&self) -> Option<koke_geom::Size<i32, koke_geom::OutputPhysical>> {
        let size = self
            .cursor_copy
            .unwrap_or(Size::from((CURSOR_PLANE, CURSOR_PLANE)));
        self.planes
            .cursor
            .then(|| koke_geom::Size::new(size.w, size.h).ok())
            .flatten()
    }

    fn follow(&mut self, output: &Output) {
        self.damage = OutputDamageTracker::from_output(output);
    }

    fn follows(&self, output: &Output) -> bool {
        matches!(self.damage.mode(), OutputModeSource::Auto(tracked) if tracked == output)
    }

    fn try_vrr(&mut self, on: bool) -> Result<VrrTry, ScanoutError> {
        let outcome = if !self.device.is_active() {
            Err(ScanoutError::Inactive)
        } else if !self.device.crtc_lit(self.crtc) {
            Ok(VrrTry::Busy)
        } else {
            Ok(self.vrr.try_on_lit_crtc(on))
        };
        self.journal.record(TtyEntry::TryVrr {
            on,
            outcome: outcome.as_ref().ok().copied(),
        });
        outcome
    }

    fn next_vrr(&self) -> bool {
        self.vrr.pending
    }

    fn vrr_change_pending(&self) -> bool {
        self.vrr.change_pending()
    }

    fn vrr_in_modeset(&mut self, on: bool) -> Result<ModesetVrr, ScanoutError> {
        // As `KmsScanout`, which asks Smithay nothing while no modeset is due: recorded only
        // when the next commit is a modeset (or on an inactive device).
        let outcome = if !self.device.is_active() {
            Err(ScanoutError::Inactive)
        } else if self.device.crtc_lit(self.crtc) {
            return Ok(ModesetVrr::NoModeset);
        } else {
            self.vrr.pending = on;
            self.vrr.prepared = false;
            Ok(ModesetVrr::Set)
        };
        self.journal.record(TtyEntry::ModesetVrr {
            on,
            outcome: outcome.as_ref().ok().copied(),
        });
        outcome
    }
}

/// The fake CRTC's VRR_ENABLED, switched as Smithay's patched surface switches it
/// (kokeWM's Smithay patch 13): a value KMS takes without a modeset is prepared and the next
/// commit carries it; a commit that fails, a resume and DPMS off put it back. A value set for
/// a modeset (`use_vrr`) waits for that modeset, also across a failed commit.
#[derive(Debug, Default)]
struct FakeVrr {
    /// As the last commit that succeeded left it, or as a resume read it back (Smithay's
    /// `current.vrr`).
    current: bool,
    /// What the next commit writes (Smithay's `pending.vrr`).
    pending: bool,
    /// `pending` was prepared without a modeset and no commit carried it yet.
    prepared: bool,
    /// KMS refuses a change without a modeset.
    needs_modeset: bool,
    /// KMS refuses a prepared change in a frame that changes what the CRTC shows.
    refused_with_changes: bool,
    /// A prepared change gives no frame of its own (Smithay before patch 13's P1-1).
    no_frames_of_their_own: bool,
    /// What each queued commit wrote.
    queued: Vec<bool>,
}

impl FakeVrr {
    /// Whether a prepared value differs from the CRTC's (patch 13's `vrr_change_pending`).
    fn change_pending(&self) -> bool {
        self.prepared && self.pending != self.current
    }

    /// The commit that carried a prepared value failed: it is put back. (A value set for a
    /// modeset stays for the next one.)
    fn settle(&mut self, carried: bool) {
        if std::mem::take(&mut self.prepared) && !carried {
            self.pending = self.current;
        }
    }

    /// A commit that succeeded wrote `pending`.
    fn committed(&mut self) {
        self.prepared = false;
        self.current = self.pending;
    }

    /// Smithay's rule for the try on a lit CRTC.
    fn try_on_lit_crtc(&mut self, on: bool) -> VrrTry {
        if !self.prepared && self.pending != self.current {
            // A value set for a modeset waits for it.
            return VrrTry::Busy;
        }
        if on == self.pending {
            return VrrTry::Prepared;
        }
        if on == self.current {
            self.pending = on;
            self.prepared = false;
            return VrrTry::Prepared;
        }
        if self.needs_modeset {
            return VrrTry::Refused;
        }
        self.pending = on;
        self.prepared = true;
        VrrTry::Prepared
    }
}

#[cfg(test)]
mod plane_tests;

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use smithay::backend::allocator::dmabuf::Dmabuf;
    use smithay::backend::allocator::format::FormatSet;
    use smithay::backend::allocator::{Allocator, Format, Fourcc, Modifier};
    use smithay::backend::renderer::Color32F;
    use smithay::backend::renderer::element::solid::SolidColorRenderElement;
    use smithay::backend::renderer::element::{Id, Kind};
    use smithay::backend::renderer::utils::CommitCounter;
    use smithay::output::{Mode, Output, PhysicalProperties, Subpixel};
    use smithay::utils::Rectangle;

    use super::{CommitFailure, DrawFailure, FakeScanout};
    use crate::drm_modifiers::I915_4_TILED;
    use crate::output::drm::{DrawnFrame, Queued, ScanoutChain, ScanoutDepth, ScanoutError};
    use crate::output::{PlaneFlags, PresentRenderer};
    use crate::testkit::memfd::MemfdAllocator;
    use crate::testkit::recording::{FenceKind, RecordedOp, RecordingRenderer};
    use crate::testkit::tty_journal::{DeviceState, TtyEntry, TtyJournal};

    /// How many draws an unchanged chain may take to settle.
    const SETTLE_DRAWS: usize = 8;

    fn formats(list: &[(Fourcc, Modifier)]) -> FormatSet {
        list.iter()
            .map(|&(code, modifier)| Format { code, modifier })
            .collect()
    }

    /// What the rig's renderer draws: XR24 LINEAR, and XR30 4-tiled or LINEAR (the memfd
    /// buffers carry the first modifier asked for).
    fn render_formats() -> FormatSet {
        formats(&[
            (Fourcc::Xrgb8888, Modifier::Linear),
            (Fourcc::Xrgb2101010, I915_4_TILED),
            (Fourcc::Xrgb2101010, Modifier::Linear),
        ])
    }

    /// Memfd buffers, counting how many were created.
    #[derive(Debug)]
    struct CountingAllocator {
        memfd: MemfdAllocator,
        created: Rc<Cell<usize>>,
    }

    impl Allocator for CountingAllocator {
        type Buffer = Dmabuf;
        type Error = <MemfdAllocator as Allocator>::Error;

        fn create_buffer(
            &mut self,
            width: u32,
            height: u32,
            fourcc: Fourcc,
            modifiers: &[Modifier],
        ) -> Result<Dmabuf, Self::Error> {
            self.created.set(self.created.get() + 1);
            self.memfd.create_buffer(width, height, fourcc, modifiers)
        }
    }

    /// A chain of a 32x16 output drawing one 8x8 element.
    struct Rig {
        chain: FakeScanout<CountingAllocator>,
        renderer: RecordingRenderer,
        journal: TtyJournal,
        /// The buffers the chain has created so far.
        created: Rc<Cell<usize>>,
        element: Id,
        commit: CommitCounter,
        _output: Output,
    }

    impl Rig {
        fn new() -> Self {
            Self::with_render_formats(render_formats())
        }

        fn with_render_formats(render_formats: FormatSet) -> Self {
            let output = Output::new(
                "fake-scanout-test".into(),
                PhysicalProperties {
                    size: (0, 0).into(),
                    subpixel: Subpixel::Unknown,
                    make: "kokeWM".into(),
                    model: "test".into(),
                    serial_number: String::new(),
                },
            );
            output.change_current_state(
                Some(Mode {
                    size: (32, 16).into(),
                    refresh: 60_000,
                }),
                None,
                None,
                None,
            );
            let journal = TtyJournal::new();
            let created = Rc::default();
            let chain = FakeScanout::new(
                &output,
                CountingAllocator {
                    memfd: MemfdAllocator::new(),
                    created: Rc::clone(&created),
                },
                render_formats,
                journal.clone(),
                DeviceState::new(),
            );
            Self {
                chain,
                renderer: RecordingRenderer::new(),
                journal,
                created,
                element: Id::new(),
                commit: CommitCounter::default(),
                _output: output,
            }
        }

        fn draw(&mut self) -> Result<DrawnFrame, ScanoutError> {
            let element = SolidColorRenderElement::new(
                self.element.clone(),
                Rectangle::new((0, 0).into(), (8, 8).into()),
                self.commit,
                Color32F::new(1.0, 0.0, 0.0, 1.0),
                Kind::Unspecified,
            );
            self.chain
                .draw(&mut self.renderer, &[element], PlaneFlags::COMPOSITE)
        }

        /// The element's contents change: the next draw has damage.
        fn change(&mut self) {
            self.commit.increment();
        }

        /// Draws, queues and flips until a draw has nothing to show.
        ///
        /// # Panics
        /// If a draw still shows something after [`SETTLE_DRAWS`] draws: a bound, so that a
        /// regression fails the test instead of spinning until memory runs out.
        fn settle(&mut self) {
            for _ in 0..SETTLE_DRAWS {
                if !self.draw().expect("drawn").changed {
                    self.journal.take();
                    return;
                }
                self.chain.queue().expect("queued");
                assert!(self.chain.flipped().expect("no error"));
            }
            panic!("the chain did not settle within {SETTLE_DRAWS} draws");
        }
    }

    /// A chain made on a fake KMS device's head (m5a-plan F1: usable without the GPU tests)
    /// holds the head's CRTC and lights it with its first commit; a turn-off KMS refuses
    /// leaves the CRTC lit with its frame on screen, one it takes turns the CRTC off, and
    /// dropping the chain lets the CRTC go.
    #[test]
    fn a_chain_on_a_heads_crtc_keeps_it_lit_while_kms_refuses_its_turn_off() {
        use crate::app::tty::outputs::{Drive, HeadKms as _, ScanoutModifiers};
        use crate::output::configure::Mode as HeadMode;
        use crate::testkit::fake_color_kms::dp2;
        use crate::testkit::fake_tty::{CRTCS, FakeKms};

        let journal = TtyJournal::new();
        let device = DeviceState::new();
        let mut kms = FakeKms::new(
            journal.clone(),
            device.clone(),
            &koke_resource::census::Census::default(),
        );
        let drive = Drive {
            crtc: CRTCS[0],
            mode: HeadMode {
                size: koke_geom::Size::new(3840, 2160).expect("a size"),
                refresh_mhz: 60_000,
            },
            modifiers: ScanoutModifiers::Explicit,
        };
        let crtc = kms.create_chain(dp2::CONNECTOR, &drive).expect("a chain");
        let mut chain = FakeScanout::on_crtc(
            crtc,
            (32, 16).into(),
            MemfdAllocator::new(),
            render_formats(),
            journal.clone(),
            device.clone(),
        );
        let mut renderer = RecordingRenderer::new();
        let element = SolidColorRenderElement::new(
            Id::new(),
            Rectangle::new((0, 0).into(), (8, 8).into()),
            CommitCounter::default(),
            Color32F::new(1.0, 0.0, 0.0, 1.0),
            Kind::Unspecified,
        );
        chain
            .draw(&mut renderer, &[element], PlaneFlags::COMPOSITE)
            .expect("drawn");
        assert_eq!(chain.queue().expect("queued"), Queued { modeset: true });
        assert!(chain.flipped().expect("no error"));
        assert!(device.crtc_lit(CRTCS[0]));

        chain.fail_next_turn_off(CommitFailure::Kms);
        let refused = chain.turn_off();
        assert!(matches!(refused, Err(ScanoutError::Kms(_))), "{refused:?}");
        assert!(device.crtc_lit(CRTCS[0]), "still lit");
        assert!(chain.on_screen().is_some(), "showing its frame");
        chain.turn_off().expect("turned off");
        assert!(!device.crtc_lit(CRTCS[0]));
        drop(chain);
        assert!(kms.driven().is_empty(), "the CRTC let go");
    }

    #[test]
    fn a_failed_queue_leaves_nothing_pending() {
        let mut rig = Rig::new();
        rig.draw().expect("drawn");
        rig.chain.fail_next_queue(CommitFailure::Kms);

        let failed = rig.chain.queue();

        assert!(matches!(failed, Err(ScanoutError::Kms(_))), "{failed:?}");
        assert!(
            !rig.chain.flipped().expect("no error"),
            "nothing is pending"
        );
        assert!(
            matches!(rig.chain.queue(), Err(ScanoutError::Kms(_))),
            "the failed frame was dropped"
        );
        let again = rig.draw().expect("drawn again");
        assert!(
            again.changed && !again.sync.contains_fence(),
            "a modeset is due, nothing changed and nothing is on screen: the buffer is queued \
             without a fence"
        );
        rig.chain.forget_contents();
        let full = rig.draw().expect("drawn in full");
        assert!(full.changed && full.sync.contains_fence());
        assert_eq!(rig.chain.queue().expect("queued"), Queued { modeset: true });
        assert!(rig.chain.flipped().expect("no error"));
        assert_eq!(rig.chain.queued(), [Queued { modeset: true }]);
    }

    /// As `DrmCompositor` (`mod.rs:2343`): a failed render drops every buffer, so the next
    /// draw renders into a new one, in full.
    #[test]
    fn a_render_failure_drops_every_buffer() {
        let mut rig = Rig::new();
        rig.settle();
        let created = rig.created.get();
        rig.change();
        rig.renderer.fail_next_finish();

        let failed = rig.draw();
        let again = rig.draw().expect("drawn");

        assert!(matches!(failed, Err(ScanoutError::Render(_))), "{failed:?}");
        assert!(again.changed);
        assert_eq!(
            rig.created.get(),
            created + 1,
            "the draw after the failure renders into a new buffer"
        );
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::Draw { full: false },
                TtyEntry::Draw { full: true }
            ]
        );
    }

    /// As `DrmCompositor` (`mod.rs:2318-2324`, `:2534-2538`): after `reset_state` within the
    /// session, a frame without damage is still queued, the one on screen (its buffer and its
    /// fence), and its commit is a page flip: the CRTC Smithay reads back is the one it
    /// committed.
    #[test]
    fn a_reset_state_shows_the_frame_on_screen_again_in_a_page_flip_when_nothing_changed() {
        let mut rig = Rig::new();
        rig.settle();
        let shown = rig.chain.current.as_ref().expect("a frame on screen");
        let (shown_slot, shown_point) = (
            shown.slot.clone().expect("a swapchain buffer"),
            RecordingRenderer::completion_point(&shown.sync),
        );

        rig.chain.resume().expect("resumed");
        let again = rig.draw().expect("drawn");
        let reshown_slot = (rig.chain.next.as_ref().expect("a frame to queue").slot)
            .clone()
            .expect("a swapchain buffer");
        let queued = rig.chain.queue().expect("queued");
        assert!(rig.chain.flipped().expect("no error"));
        let after = rig.draw().expect("drawn");

        assert!(again.changed, "a frame is due after reset_state");
        assert!(!again.rendered, "the renderer drew nothing");
        assert!(
            Rc::ptr_eq(&reshown_slot, &shown_slot),
            "the buffer on screen, not the one just acquired"
        );
        assert!(shown_point.is_some());
        assert_eq!(
            RecordingRenderer::completion_point(&again.sync),
            shown_point,
            "with the fence of its drawing"
        );
        assert_eq!(queued, Queued { modeset: false });
        assert!(!after.changed);
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::ChainResume,
                TtyEntry::Draw { full: false },
                TtyEntry::Queue { modeset: false },
                TtyEntry::Flip,
                TtyEntry::Draw { full: false }
            ]
        );
    }

    /// The session's resume: its activation turned the outputs off, so the commit after
    /// `reset_state` is a modeset, also with nothing changed; it stays due through a refused
    /// commit, and the commit after it is a page flip.
    #[test]
    fn the_commit_after_the_outputs_were_turned_off_is_a_modeset() {
        let mut rig = Rig::new();
        rig.settle();

        rig.chain.turn_outputs_off();
        rig.chain.resume().expect("resumed");
        let again = rig.draw().expect("drawn");
        rig.chain.fail_next_queue(CommitFailure::Kms);
        let refused = rig.chain.queue();
        rig.draw().expect("drawn again");
        let queued = rig.chain.queue().expect("queued");
        assert!(rig.chain.flipped().expect("no error"));
        rig.change();
        rig.draw().expect("drawn");
        let next = rig.chain.queue().expect("queued");

        assert!(again.changed, "a modeset is due");
        assert!(matches!(refused, Err(ScanoutError::Kms(_))), "{refused:?}");
        assert_eq!(queued, Queued { modeset: true }, "the refused modeset");
        assert_eq!(next, Queued { modeset: false });
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::ChainResume,
                TtyEntry::Draw { full: false },
                TtyEntry::Queue { modeset: true },
                TtyEntry::Draw { full: false },
                TtyEntry::Queue { modeset: true },
                TtyEntry::Flip,
                TtyEntry::Draw { full: false },
                TtyEntry::Queue { modeset: false }
            ]
        );
    }

    /// Each half of the rule alone: a frame without damage is still queued while the CRTC is
    /// off (here without a `reset_state`), and after a `reset_state` until a frame is queued,
    /// a refused commit leaving `reset_pending` set (`mod.rs:2577`).
    #[test]
    fn a_frame_without_damage_is_due_while_the_crtc_is_off_and_through_a_refused_commit() {
        let mut rig = Rig::new();
        rig.settle();

        rig.chain.turn_outputs_off();
        let off = rig.draw().expect("drawn");
        let modeset = rig.chain.queue().expect("queued");
        assert!(rig.chain.flipped().expect("no error"));
        rig.settle();
        rig.chain.resume().expect("resumed");
        rig.draw().expect("drawn");
        rig.chain.fail_next_queue(CommitFailure::Kms);
        let refused = rig.chain.queue();
        let again = rig.draw().expect("drawn again");
        let flip = rig.chain.queue().expect("queued");

        assert!(off.changed, "the CRTC is off: a modeset is due");
        assert_eq!(modeset, Queued { modeset: true });
        assert!(matches!(refused, Err(ScanoutError::Kms(_))), "{refused:?}");
        assert!(again.changed, "reset_pending survives the refused commit");
        assert_eq!(flip, Queued { modeset: false });
    }

    #[test]
    fn needs_sync_follows_fencing_and_the_fence() {
        fn needs_sync(rig: &mut Rig, fencing: bool, kind: FenceKind) -> bool {
            rig.chain.set_fencing(fencing);
            rig.renderer.set_fence_kind(kind);
            rig.chain.forget_contents();
            rig.draw().expect("drawn").needs_sync
        }
        let mut rig = Rig::new();

        assert!(!needs_sync(&mut rig, true, FenceKind::Pipe));
        assert!(!needs_sync(&mut rig, true, FenceKind::PendingExportFails));
        assert!(needs_sync(&mut rig, true, FenceKind::SignaledUnexportable));
        assert!(needs_sync(&mut rig, false, FenceKind::Pipe));
    }

    /// An injected exhaustion fails the next draw only, which draws nothing (a draw recorded
    /// as not full) and keeps the chain's buffers.
    #[test]
    fn an_injected_exhaustion_fails_the_next_draw_only() {
        let mut rig = Rig::new();
        rig.settle();
        let created = rig.created.get();
        rig.change();
        rig.chain.fail_next_draw(DrawFailure::Exhausted);

        let failed = rig.draw();
        let again = rig.draw().expect("drawn");

        assert!(matches!(failed, Err(ScanoutError::Exhausted)), "{failed:?}");
        assert!(again.changed);
        assert_eq!(rig.created.get(), created, "no buffer was dropped");
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::Draw { full: false },
                TtyEntry::Draw { full: false }
            ]
        );
    }

    /// An injected render failure fails the next draw only and, as a failed render does
    /// (`mod.rs:2343`), drops every buffer: the draw after it renders into a new one, in full.
    #[test]
    fn an_injected_render_failure_drops_every_buffer() {
        let mut rig = Rig::new();
        rig.settle();
        let created = rig.created.get();
        rig.change();
        rig.chain.fail_next_draw(DrawFailure::Render);

        let failed = rig.draw();
        let again = rig.draw().expect("drawn");

        assert!(matches!(failed, Err(ScanoutError::Render(_))), "{failed:?}");
        assert!(again.changed);
        assert_eq!(rig.created.get(), created + 1);
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::Draw { full: false },
                TtyEntry::Draw { full: true }
            ]
        );
    }

    /// Draws told to fail keep failing, each as an injected render failure, until the test
    /// says otherwise; a failure injected into the next draw comes first.
    #[test]
    fn draws_told_to_fail_keep_failing_until_told_otherwise() {
        let mut rig = Rig::new();
        rig.settle();
        rig.change();
        rig.chain.fail_draws(Some(DrawFailure::Render));
        rig.chain.fail_next_draw(DrawFailure::Exhausted);

        let failed: Vec<_> = (0..4).map(|_| rig.draw()).collect();
        rig.chain.fail_draws(None);
        let again = rig.draw().expect("drawn");

        assert!(
            matches!(failed[0], Err(ScanoutError::Exhausted)),
            "{failed:?}"
        );
        assert!(
            failed[1..]
                .iter()
                .all(|draw| matches!(draw, Err(ScanoutError::Render(_)))),
            "{failed:?}"
        );
        assert!(again.changed);
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::Draw { full: false },
                TtyEntry::Draw { full: false },
                TtyEntry::Draw { full: false },
                TtyEntry::Draw { full: false },
                TtyEntry::Draw { full: true }
            ],
            "every draw recorded, the one after the failures in full"
        );
    }

    /// An injected resume failure is recorded as a resume and changes nothing: a frame
    /// without damage stays empty until a resume succeeds.
    #[test]
    fn an_injected_resume_failure_is_recorded_and_returned_once() {
        let mut rig = Rig::new();
        rig.settle();
        rig.chain.fail_next_resume();

        let failed = rig.chain.resume();
        let unchanged = rig.draw().expect("drawn");
        rig.chain.resume().expect("resumed");
        let again = rig.draw().expect("drawn");

        assert!(matches!(failed, Err(ScanoutError::Kms(_))), "{failed:?}");
        assert!(!unchanged.changed, "nothing to queue");
        assert!(again.changed, "a frame is due after reset_state");
        assert!(!again.rendered, "the renderer drew nothing");
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::ChainResume,
                TtyEntry::Draw { full: false },
                TtyEntry::ChainResume,
                TtyEntry::Draw { full: false }
            ]
        );
    }

    /// The chain starts with XR24 and the renderer's modifiers for it.
    #[test]
    fn a_new_chain_has_the_render_modifiers_of_xrgb8888() {
        let rig = Rig::with_render_formats(formats(&[
            (Fourcc::Xrgb2101010, Modifier::Linear),
            (Fourcc::Xrgb8888, I915_4_TILED),
            (Fourcc::Argb8888, Modifier::I915_x_tiled),
            (Fourcc::Xrgb8888, Modifier::Linear),
        ]));

        assert_eq!(
            rig.chain.format(),
            (Fourcc::Xrgb8888, vec![I915_4_TILED, Modifier::Linear])
        );
    }

    /// As `KmsScanout` asks: the new depth's opaque fourcc with the renderer's modifiers for
    /// it, not the modifiers of the buffers it replaces.
    #[test]
    fn set_format_asks_for_the_render_modifiers_of_the_new_fourcc() {
        let mut rig = Rig::new();
        rig.settle();

        rig.chain
            .set_format(ScanoutDepth::Bits10)
            .expect("the renderer draws XR30");

        assert_eq!(
            rig.chain.format(),
            (Fourcc::Xrgb2101010, vec![I915_4_TILED, Modifier::Linear])
        );
        rig.chain
            .set_format(ScanoutDepth::Bits8)
            .expect("the renderer draws XR24");
        assert_eq!(
            rig.chain.format(),
            (Fourcc::Xrgb8888, vec![Modifier::Linear])
        );
    }

    /// KmsScanout can use AR30 storage when XR30 is unavailable.
    #[test]
    fn set_format_uses_alpha_storage_when_only_ar30_is_available() {
        let mut rig = Rig::with_render_formats(formats(&[
            (Fourcc::Xrgb8888, Modifier::Linear),
            (Fourcc::Argb2101010, Modifier::Linear),
        ]));
        rig.settle();
        let created = rig.created.get();
        rig.chain.set_format(ScanoutDepth::Bits10).expect("AR30");
        assert_eq!(
            rig.chain.format(),
            (Fourcc::Argb2101010, vec![Modifier::Linear])
        );
        assert_eq!(rig.chain.depth(), ScanoutDepth::Bits10);
        assert_eq!(rig.created.get(), created + 1);
    }

    /// Without either ten-bit format the old swapchain stays.
    #[test]
    fn set_format_to_a_fourcc_the_renderer_cannot_draw_fails_and_keeps_the_buffers() {
        let mut rig = Rig::with_render_formats(formats(&[(Fourcc::Xrgb8888, Modifier::Linear)]));
        rig.settle();
        let created = rig.created.get();

        let failed = rig.chain.set_format(ScanoutDepth::Bits10);

        assert!(
            matches!(
                failed,
                Err(ScanoutError::NoRenderFormat(Fourcc::Xrgb2101010))
            ),
            "{failed:?}"
        );
        assert_eq!(rig.created.get(), created, "nothing was allocated");
        assert_eq!(
            rig.journal.take(),
            [TtyEntry::SetFormat(ScanoutDepth::Bits10)]
        );
        assert_draws_into_the_old_buffers(&mut rig);
    }

    /// As `DrmCompositor::set_format` (`mod.rs:2780-2801`, `:1505-1580`): a new swapchain of
    /// the format `KmsScanout` asks for, whose first buffer is allocated to be tested, and
    /// nothing committed; the next draw renders into that buffer, in full.
    #[test]
    fn set_format_draws_the_next_frame_in_full_into_a_buffer_of_the_new_depth() {
        let mut rig = Rig::new();
        rig.settle();
        let created = rig.created.get();

        assert_eq!(rig.chain.depth(), ScanoutDepth::Bits8);
        rig.chain
            .set_format(ScanoutDepth::Bits10)
            .expect("the fake takes any depth");
        assert_eq!(rig.chain.depth(), ScanoutDepth::Bits10);
        let tested = rig.created.get();
        let drawn = rig.draw().expect("drawn");

        assert_eq!(
            tested,
            created + 1,
            "the first buffer is allocated and tested"
        );
        assert!(drawn.changed, "a new buffer has no contents");
        assert_eq!(
            rig.created.get(),
            tested,
            "the draw renders into the tested buffer"
        );
        let bound = rig.renderer.resource_ops().last();
        assert!(
            matches!(
                bound,
                Some(RecordedOp::Bind { format, .. })
                    if *format == Format { code: Fourcc::Xrgb2101010, modifier: I915_4_TILED }
            ),
            "{bound:?}"
        );
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::SetFormat(ScanoutDepth::Bits10),
                TtyEntry::Draw { full: true }
            ]
        );
        assert_eq!(
            rig.chain.queue().expect("queued"),
            Queued { modeset: false }
        );
    }

    /// Asserts that the chain still draws into its 8-bit buffers, with their ages: the next
    /// change is drawn in part, into XR24.
    fn assert_draws_into_the_old_buffers(rig: &mut Rig) {
        assert_eq!(rig.chain.depth(), ScanoutDepth::Bits8);
        rig.change();
        rig.draw().expect("drawn");
        let bound = rig.renderer.resource_ops().last();
        assert!(
            matches!(
                bound,
                Some(RecordedOp::Bind { format, .. })
                    if *format == Format { code: Fourcc::Xrgb8888, modifier: Modifier::Linear }
            ),
            "{bound:?}"
        );
        assert_eq!(rig.journal.take(), [TtyEntry::Draw { full: false }]);
    }

    /// As Smithay, whose TEST_ONLY commit of the tested buffer fails with `DeviceInactive`
    /// (`surface/atomic.rs:699-700`): the old swapchain stays.
    #[test]
    fn set_format_on_an_inactive_device_fails_and_keeps_the_buffers() {
        let mut rig = Rig::new();
        rig.settle();
        rig.chain.set_active(false);

        let failed = rig.chain.set_format(ScanoutDepth::Bits10);
        rig.chain.set_active(true);

        assert!(matches!(failed, Err(ScanoutError::Inactive)), "{failed:?}");
        assert_eq!(
            rig.journal.take(),
            [TtyEntry::SetFormat(ScanoutDepth::Bits10)]
        );
        assert_draws_into_the_old_buffers(&mut rig);
    }

    /// An injected failure fails the next `set_format` only, as KMS refusing its TEST_ONLY
    /// commit: the old swapchain stays, and the next `set_format` succeeds.
    #[test]
    fn an_injected_set_format_failure_keeps_the_buffers_once() {
        let mut rig = Rig::new();
        rig.settle();
        rig.chain.fail_next_set_format(CommitFailure::NotMaster);

        let failed = rig.chain.set_format(ScanoutDepth::Bits10);

        assert!(matches!(failed, Err(ScanoutError::NotMaster)), "{failed:?}");
        assert_eq!(
            rig.journal.take(),
            [TtyEntry::SetFormat(ScanoutDepth::Bits10)]
        );
        assert_draws_into_the_old_buffers(&mut rig);
        rig.chain
            .set_format(ScanoutDepth::Bits10)
            .expect("the failure was injected once");
    }

    /// The next call spends an injected failure also when it fails before its TEST_ONLY
    /// commit, so that the failure never moves on to a later call such as a rollback.
    #[test]
    fn an_injected_set_format_failure_is_spent_by_a_call_that_fails_before_its_test() {
        let mut rig = Rig::with_render_formats(formats(&[(Fourcc::Xrgb8888, Modifier::Linear)]));
        rig.settle();

        rig.chain.fail_next_set_format(CommitFailure::Kms);
        let unrenderable = rig.chain.set_format(ScanoutDepth::Bits10);
        let rollback = rig.chain.set_format(ScanoutDepth::Bits8);
        rig.chain.fail_next_set_format(CommitFailure::Kms);
        rig.chain.set_active(false);
        let inactive = rig.chain.set_format(ScanoutDepth::Bits8);
        rig.chain.set_active(true);
        let resumed = rig.chain.set_format(ScanoutDepth::Bits8);

        assert!(
            matches!(
                unrenderable,
                Err(ScanoutError::NoRenderFormat(Fourcc::Xrgb2101010))
            ),
            "{unrenderable:?}"
        );
        assert!(rollback.is_ok(), "{rollback:?}");
        assert!(
            matches!(inactive, Err(ScanoutError::Inactive)),
            "{inactive:?}"
        );
        assert!(resumed.is_ok(), "{resumed:?}");
    }

    #[test]
    fn an_inactive_device_refuses_draws_and_queues_but_still_flips() {
        let mut rig = Rig::new();
        rig.draw().expect("drawn");
        rig.chain.queue().expect("queued");

        rig.chain.set_active(false);

        assert!(
            rig.chain.flipped().expect("no error"),
            "the event still comes"
        );
        assert!(matches!(rig.draw(), Err(ScanoutError::Inactive)));
        assert!(matches!(rig.chain.queue(), Err(ScanoutError::Inactive)));
        rig.chain.set_active(true);
        assert!(rig.draw().expect("drawn").changed);
    }

    /// m2-plan 3.26 (O5): after the CRTC is turned off, the next commit is a modeset, also
    /// with nothing changed; on an inactive device it is refused.
    #[test]
    fn turning_the_crtc_off_makes_the_next_commit_a_modeset() {
        let mut rig = Rig::new();
        rig.settle();

        rig.chain.turn_off().expect("turned off");
        let drawn = rig.draw().expect("drawn");
        let queued = rig.chain.queue().expect("queued");

        assert!(drawn.changed, "a modeset is due");
        assert_eq!(queued, Queued { modeset: true });
        assert_eq!(
            rig.journal.take(),
            [
                TtyEntry::TurnOff,
                TtyEntry::Draw { full: false },
                TtyEntry::Queue { modeset: true }
            ]
        );
        assert!(rig.chain.flipped().expect("no error"));

        rig.chain.set_active(false);
        assert!(matches!(rig.chain.turn_off(), Err(ScanoutError::Inactive)));
    }
}

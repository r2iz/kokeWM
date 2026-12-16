// SPDX-License-Identifier: GPL-3.0-or-later
//! What a frame may show on the planes of its CRTC besides the primary plane's composited
//! buffer ([`PlaneFlags`], the wished path), and what it showed there ([`PlaneOutcome`], the
//! taken path) (ADR-028 decision 7, m5a-tables 3.1).
//!
//! The plane policy (`output::planes`) decides the flags; a scanout chain tries them
//! (`ScanoutChain::draw`) and says what it took. The two never mix: a frame's flags say what
//! the chain may try, not what it got. The only Smithay types here are an element's [`Id`]
//! and the client [`Buffer`] a plane scans out.

use std::collections::HashMap;

use smithay::backend::renderer::element::Id;
use smithay::backend::renderer::utils::Buffer;

/// The planes a frame may show elements on directly, instead of compositing them into the
/// primary plane's buffer. [`PlaneFlags::COMPOSITE`] (the default) allows none: every element
/// is composited, as before M5a.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct PlaneFlags {
    /// A client buffer of the scanout format may show on the primary plane. Smithay tries the
    /// last element left, of any kind: the flag is all that keeps an element off it.
    pub(crate) primary: bool,
    /// Client buffers of `Kind::ScanoutCandidate` (or `Kind::Cursor`) elements may show on
    /// overlay planes.
    pub(crate) overlay: bool,
    /// A `Kind::Cursor` element may show on the cursor plane.
    pub(crate) cursor: bool,
    /// A frame that would change the cursor plane alone is not queued (an output whose
    /// cursor follows the content's rate under VRR, m5a-plan 3 の 16).
    pub(crate) skip_cursor_only_updates: bool,
}

impl PlaneFlags {
    /// Every element composited by the renderer.
    pub(crate) const COMPOSITE: Self = Self {
        primary: false,
        overlay: false,
        cursor: false,
        skip_cursor_only_updates: false,
    };
}

/// What one frame showed on its CRTC's planes, as the chain took them: the primary plane's
/// path, the client buffers on overlay planes, the cursor, and how each element of the frame
/// was shown. Default: everything composited, no element known (a presenter without planes).
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PlaneOutcome {
    pub(crate) primary: PrimaryOutcome,
    /// The client buffers on overlay planes, front to back.
    pub(crate) overlays: Vec<ScannedOut>,
    pub(crate) cursor: CursorOutcome,
    /// How each element of the frame was shown, by its id.
    pub(crate) elements: HashMap<Id, ElementOutcome>,
    /// The planes the frame was drawn allowing: its wish, or none when its presenter
    /// composited it whatever the wish (the first frame after a device rebuild, a frame that
    /// carries a VRR value). A plane it did not allow tells nothing of the buffers it would
    /// have tried.
    pub(crate) allowed: PlaneFlags,
}

/// What the primary plane shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum PrimaryOutcome {
    /// The renderer's composited buffer (also when it was not drawn again).
    #[default]
    Composited,
    /// An element's client buffer, scanned out directly.
    Scanout(ScannedOut),
}

/// An element whose client buffer a plane scans out.
#[derive(Clone, Debug)]
pub(crate) struct ScannedOut {
    pub(crate) id: Id,
    pub(crate) buffer: Buffer,
}

impl PartialEq for ScannedOut {
    /// The same element showing the same `wl_buffer`.
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && *self.buffer == *other.buffer
    }
}

/// Where the cursor of a frame (its front-most visible `Kind::Cursor` element) showed.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum CursorOutcome {
    /// No cursor was offered to a plane: the frame has no visible `Kind::Cursor` element
    /// (the cursor is hidden, or composited as an ordinary element because it does not want
    /// the plane).
    #[default]
    NotOffered,
    /// The renderer composited a `Kind::Cursor` element because the frame did not allow the
    /// cursor plane (the composited frame after a device rebuild).
    Composited,
    /// The cursor plane shows it.
    OnPlane,
    /// An overlay plane shows it (Smithay tries `Kind::Cursor` elements on overlays too).
    OnOverlay,
    /// The frame allowed the cursor plane, and the renderer composited the cursor in the
    /// same frame because no plane took it.
    NotTaken(NotTakenAt),
}

/// Where the cursor plane failed to take a cursor (m5a-tables 2.3). Smithay does not say
/// it, so `KmsScanout` reports [`Unknown`](Self::Unknown); the others are what the fake
/// chain can be told to fail at.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the fake chain knows the point (KmsScanout: Unknown, P1)"
    )
)]
pub(crate) enum NotTakenAt {
    /// No cursor plane could be claimed.
    Claim,
    /// The cursor's buffer could not be allocated.
    Allocate,
    /// Its framebuffer could not be made.
    Export,
    /// The cursor could not be copied into it.
    Copy,
    /// KMS refused it in a TEST_ONLY commit.
    Test,
    /// Not known.
    Unknown,
}

/// How one element of a frame was shown.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ElementOutcome {
    /// A plane scans its buffer out directly.
    ZeroCopy,
    /// The renderer composited it; with the reason a plane did not take it, if it was tried.
    Rendering(Option<RenderingFallback>),
    /// It is not visible on the output.
    Skipped,
}

/// Why a plane did not take an element it was offered (Smithay's `RenderingReason`).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum RenderingFallback {
    /// No plane takes its buffer's format and modifier.
    FormatUnsupported,
    /// A plane could take it, but its framebuffer or test failed.
    ScanoutFailed,
}

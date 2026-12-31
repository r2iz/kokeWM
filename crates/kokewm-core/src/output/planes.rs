// SPDX-License-Identifier: GPL-3.0-or-later
//! The plane policy (m5a-plan 4.3a and 4.3b, ADR-028 decisions 3–6, 8 and 9, the tables of
//! `docs/design/m5a-tables.md` 1 and 2, with M6's rows for the policy's cursors, m6-plan
//! 4.8): from what the app knows of an output and of its next frame, which planes kokeWM
//! wants Smithay to try — client buffers on the primary and the overlay planes, the cursor
//! on the cursor plane — each decision with its reason.
//!
//! [`decide`] gives the wished path only: Smithay tries it and may take less. What it took
//! is read from the frame's outcome, never from the wish (ADR-028 decision 7). The module
//! knows no Smithay type: the chain maps [`PlaneFlags`] and [`Candidate`] to Smithay's frame
//! flags and element kinds. The flags and the point where the cursor plane was not taken
//! ([`NotTakenAt`]) are the chain's own types (`output::scanout_planes`), so a wish goes to
//! the chain as it is. There is no flag for the primary plane's scanout of any element
//! (m5a-plan 3 の 2) nor for underlays (3 の 7).
//!
//! The kinds narrow the overlay and the cursor planes only: Smithay tries the primary plane
//! for the last element left, whatever its kind (`render_frame`, `try_assign_primary_plane`).
//! So the primary flag rises only with a tried primary candidate, which the facts' gatherer
//! picks so that nothing else can be that element (m5a-tables 1.2 and 1.3, CP-M5a-1 C2-1).

use std::sync::Arc;

use koke_color::{EncodePlan, Lut3, ScanoutBlock, ScanoutEligibility};
use koke_geom::{OutputPhysical, Size, Transform};

use super::scanout_planes::{NotTakenAt, PlaneFlags};

/// What the plane policy reads of an output.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct OutputFacts {
    pub(crate) encode: EncodeFacts,
    /// The LUT the encode shows the output's own frames through (ADR-048), if any: a plane
    /// bypasses it.
    pub(crate) lut: Option<Arc<Lut3>>,
    /// The depth of the output's scanout buffers.
    pub(crate) depth: Depth,
    pub(crate) transform: Transform,
    /// The capture that rides on the output's frames (of the output or a region of it, a
    /// screenshot). A window's capture, drawn from the window's layer, is no capture here.
    pub(crate) capture: Capture,
    /// Whether the output shows the capture indicator's badge (m6-plan 4.6 and 4.12), or a
    /// pick's cover (X3): drawn on the composited scanout, which a plane would cover or
    /// replace.
    pub(crate) indicator: bool,
    /// Whether the session is locked.
    pub(crate) locked: bool,
    /// The largest cursor image the output's cursor plane takes, or `None` without one.
    pub(crate) cursor_plane: Option<Size<i32, OutputPhysical>>,
    /// Whether the output's cursor plane has verified `ARGB8888 + Linear` format support and
    /// premultiplied (or default) pixel blend mode, required before submitting pre-encoded
    /// HDR10 cursor pixels.
    pub(crate) cursor_plane_hdr_verified: bool,
    /// The last point at which the cursor plane was not taken, while the output rests from
    /// wanting the plane after repeated refusals.
    pub(crate) cursor_rest: Option<NotTakenAt>,
    /// Whether cursor-only updates wait for the next content frame (a VRR output whose
    /// content runs at its own rate, ADR-028 decision 17).
    pub(crate) cursor_throttled: bool,
    pub(crate) settings: PlaneSettings,
}

/// The color properties of an output's encode that decide whether a plane, which
/// bypasses the encode, shows what composition would (m5a-plan 3 の 3).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct EncodeFacts {
    /// [`EncodePlan::code_values_pass_through`].
    pub(crate) code_values_pass_through: bool,
    /// [`EncodePlan::blends_in_code_space`].
    pub(crate) blends_in_code_space: bool,
    /// Whether the output's encode is PQ/BT.2020 (`EncodePlan::pq().is_some()`).
    pub(crate) pq: bool,
}

impl EncodeFacts {
    /// The properties of `plan`.
    pub(crate) fn of(plan: &EncodePlan) -> Self {
        Self {
            code_values_pass_through: plan.code_values_pass_through(),
            blends_in_code_space: plan.blends_in_code_space(),
            pq: plan.pq().is_some(),
        }
    }
}

/// The bits per color component of an output's scanout buffers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Depth {
    Bits8,
    Bits10,
}

/// The capture riding on an output's frames, by how it shows the cursor.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Capture {
    None,
    /// The frames show no cursor (hidden, or beside them as metadata).
    NoCursor,
    /// The capture's encode reads the output's cursor tile.
    Embedded,
}

/// The user's switches (`[scanout]`, `[cursor]`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct PlaneSettings {
    pub(crate) direct: bool,
    pub(crate) overlay: bool,
    pub(crate) rgb10: bool,
    pub(crate) hdr10: bool,
    pub(crate) cursor_plane: bool,
    pub(crate) hdr_cursor_plane: bool,
}

/// What the plane policy reads of an output's next frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FrameFacts {
    /// Whether an element reads the framebuffer under it (M4's backdrop).
    pub(crate) framebuffer_effect: bool,
    /// Whether a post pass (M4's zoom, fisheye) reads the whole scene.
    pub(crate) post_pass: bool,
    pub(crate) cursor: CursorFacts,
    /// Whether the pixels the cursor has for its plane went through the output's LUT.
    pub(crate) cursor_corrected: bool,
    /// A cursor of the policy's that decorates the plain one (m6-plan 4.8, DECORATE) on the
    /// output: on the cursor plane as one picture with the plain cursor ([`PlaneWish::joined`]),
    /// or else drawn in the cursor tile under it, which composites the primary plane. One
    /// without the plain cursor there is [`CursorFacts::Policy`].
    pub(crate) cursor_decoration: Option<DecorationFacts>,
    /// The front-most surface of the output's front-most fullscreen window (or of the lock
    /// surface's tree), if it covers the output opaquely with nothing but the cursor in front
    /// of it; its buffer's facts are the worst of the tree's that a plane could scan out.
    pub(crate) primary_candidate: Option<SourceFacts>,
    /// The windows' surfaces that look like video, the largest on the output first.
    pub(crate) overlay_candidates: Vec<SourceFacts>,
}

impl FrameFacts {
    fn needs_cursor_composition(&self) -> bool {
        self.framebuffer_effect || self.post_pass || self.cursor_decoration.is_some()
    }

    /// Whether the frame draws a cursor of the policy's in the cursor tile, which composites
    /// the primary plane, with its cursor wished on `path`: one that decorates the plain
    /// cursor and is not `joined` with it, or one without it that is not for the cursor plane.
    fn composites_policy_cursor(&self, path: CursorPath, joined: bool) -> bool {
        match self.cursor_decoration {
            Some(_) => !joined,
            None => matches!(self.cursor, CursorFacts::Policy { .. }) && path != CursorPath::Plane,
        }
    }
}

/// A cursor of the policy's that decorates the plain one.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct DecorationFacts {
    /// The size of the one picture that the two make, if they can be joined (both are pictures
    /// in memory that show as they are).
    pub(crate) joined_size: Option<Size<i32, OutputPhysical>>,
}

/// What the plane policy reads of a surface that might be scanned out.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct SourceFacts {
    pub(crate) buffer: SourceBuffer,
    /// Whether the window shows as it is (no effect of M4's under way).
    pub(crate) visual_identity: bool,
    /// Whether the window is drawn from its layer (M4's G6).
    pub(crate) uses_layer: bool,
    /// Whether this is the session lock's surface.
    pub(crate) lock_surface: bool,
}

/// A surface's buffer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SourceBuffer {
    /// shm or a solid color: nothing a plane can show.
    NotDmabuf,
    /// A dmabuf, and whether it may bypass composition as it is: its format, alpha mode,
    /// representation and decode (ADR-029 decisions 27 and 28; the output's half, an encode
    /// that changes code values, is the planes' row `Encode(Hdr)`).
    Dmabuf(ScanoutEligibility),
}

/// The class of a buffer's format, as far as scanout cares (m5a-plan 3 の 3): what the
/// dmabuf feedback's scanout tranche offers.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum FormatClass {
    Rgb8,
    Rgb10,
    Yuv,
    Other,
}

/// The DRM fourcc of four ASCII characters.
const fn fourcc(code: &[u8; 4]) -> u32 {
    u32::from_le_bytes(*code)
}

const RGB8: [u32; 4] = [
    fourcc(b"XR24"),
    fourcc(b"AR24"),
    fourcc(b"XB24"),
    fourcc(b"AB24"),
];

const RGB10: [u32; 8] = [
    fourcc(b"XR30"),
    fourcc(b"AR30"),
    fourcc(b"XB30"),
    fourcc(b"AB30"),
    fourcc(b"RX30"),
    fourcc(b"RA30"),
    fourcc(b"BX30"),
    fourcc(b"BA30"),
];

const YUV: [u32; 18] = [
    fourcc(b"NV12"),
    fourcc(b"NV21"),
    fourcc(b"NV16"),
    fourcc(b"NV61"),
    fourcc(b"NV24"),
    fourcc(b"NV42"),
    fourcc(b"P010"),
    fourcc(b"P012"),
    fourcc(b"P016"),
    fourcc(b"P210"),
    fourcc(b"YUYV"),
    fourcc(b"YVYU"),
    fourcc(b"UYVY"),
    fourcc(b"VYUY"),
    fourcc(b"AYUV"),
    fourcc(b"XYUV"),
    fourcc(b"YU12"),
    fourcc(b"YV12"),
];

impl FormatClass {
    /// The class of the DRM format `fourcc`: XRGB8888, ARGB8888, XBGR8888 and ABGR8888 are
    /// [`Rgb8`](Self::Rgb8), the 2:10:10:10 RGB formats [`Rgb10`](Self::Rgb10), the common
    /// YUV formats (NV12, P010, packed 4:2:2 and the planar 4:2:0 ones)
    /// [`Yuv`](Self::Yuv), and any other [`Other`](Self::Other).
    pub(crate) fn of(fourcc: u32) -> Self {
        if RGB8.contains(&fourcc) {
            Self::Rgb8
        } else if RGB10.contains(&fourcc) {
            Self::Rgb10
        } else if YUV.contains(&fourcc) {
            Self::Yuv
        } else {
            Self::Other
        }
    }
}

/// The cursor of an output's next frame. Sizes are in physical pixels: a theme image has
/// one texel per physical pixel (ADR-009 decision 1).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorFacts {
    Hidden,
    /// The picture of a cursor of the policy's that shows without the plain one (m6-plan 4.8:
    /// REPLACE, or a decoration of a plain cursor on another output), as it is now: a live
    /// one's changes while it moves.
    Policy {
        /// The size of the picture.
        picture_size: Size<i32, OutputPhysical>,
        /// The size it shows at on the output.
        shown_size: Size<i32, OutputPhysical>,
    },
    /// A theme image made for the output.
    Theme {
        size: Size<i32, OutputPhysical>,
        /// Whether every pixel's alpha is either `0` or `255` (required for HDR10 cursor plane).
        binary_alpha: bool,
    },
    /// A client's cursor surface.
    Surface {
        /// Whether the surface has subsurfaces.
        tree: bool,
        buffer: CursorBuffer,
        /// Whether its buffer may bypass composition as it is (ADR-029 decision 27: the
        /// value a window's surface is judged by too). A theme image always may.
        color: ScanoutEligibility,
        /// Whether every pixel's alpha is either `0` or `255` (required for HDR10 cursor plane).
        binary_alpha: bool,
        /// The size of the buffer.
        buffer_size: Size<i32, OutputPhysical>,
        /// The size the surface shows at on the output.
        shown_size: Size<i32, OutputPhysical>,
    },
}

impl CursorFacts {
    fn has_binary_alpha(&self) -> bool {
        match *self {
            Self::Hidden => true,
            Self::Policy { .. } => false,
            Self::Theme { binary_alpha, .. } | Self::Surface { binary_alpha, .. } => binary_alpha,
        }
    }
}

/// A cursor surface's buffer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorBuffer {
    ShmArgb8888,
    /// shm in another format (XRGB8888 among them).
    ShmOther,
    Dmabuf,
}

/// The planes kokeWM wants Smithay to try for a frame, with the reasons.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlaneWish {
    pub(crate) flags: PlaneFlags,
    pub(crate) scanout: ScanoutWish,
    pub(crate) cursor: CursorWish,
    /// The cursor plane is to show the plain cursor and the policy's that decorates it as one
    /// picture.
    pub(crate) joined: bool,
}

/// The scanout decisions of a frame (m5a-tables 1.2 and 1.3).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScanoutWish {
    pub(crate) primary: ScanoutReason,
    pub(crate) overlay: ScanoutReason,
    /// The verdict on [`FrameFacts::primary_candidate`].
    pub(crate) primary_candidate: Option<Candidate>,
    /// The verdicts on [`FrameFacts::overlay_candidates`], in their order.
    pub(crate) overlay_candidates: Vec<Candidate>,
}

/// Why a plane's scanout is allowed or not (m5a-tables 1.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ScanoutReason {
    /// `[scanout] direct = false`.
    Disabled,
    /// A capture rides on the output's frames.
    Capture,
    /// The output shows the capture indicator's badge (m6-plan 4.12): something captures,
    /// maybe not this output.
    Indicator,
    /// The session is locked: the primary plane is allowed for the lock surface only, the
    /// overlay planes not at all.
    Locked,
    Encode(EncodeBlock),
    FramebufferEffect,
    PostPass,
    /// A cursor of the policy's shows on the output, drawn in the cursor tile (m6-plan 4.8):
    /// the primary plane composites; the overlay planes stay as they are.
    CursorDecoration,
    /// A composited (software) cursor is visible on an opt-in 10-bit SDR or HDR10 output,
    /// so direct scanout is kept off to avoid plane/cursor blending or ordering errors.
    SoftwareCursor,
    /// `[scanout] overlay = false`.
    OverlayDisabled,
    /// Allowed, with nothing to try: the primary plane's flag stays down, the overlay
    /// planes' rises.
    NoCandidate,
    /// Allowed: the primary plane's flag rises if its candidate is tried, the overlay planes'
    /// rises.
    Allowed,
}

/// Why the output's encode keeps client buffers off the planes.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum EncodeBlock {
    /// The encode changes code values.
    Hdr,
    /// The output's frames are shown through a LUT.
    Corrected,
    /// The scanout buffers have 10 bits per component.
    Depth10,
}

/// The verdict on a candidate surface: whether Smithay may try it on a plane (its element
/// is a scanout candidate) or not (its element's kind is left unspecified). The kind keeps an
/// element off the overlay planes only; the primary plane is kept off by its flag, which
/// rises only with a tried primary candidate.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Candidate {
    Try,
    Not(CandidateReason),
}

/// Why a candidate surface is not tried (m5a-tables 1.3).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CandidateReason {
    NotDmabuf,
    /// An effect of M4's shows the window other than as it is.
    Effect,
    Layer,
    /// Its buffer may not bypass composition as it is: not 8-bit RGB, or its color state
    /// is not composition's identity (ADR-029 decision 27).
    Ineligible(ScanoutBlock),
    /// A window's surface while the session is locked.
    Locked,
    /// The plane's scanout is not allowed (the plane's [`ScanoutReason`] says why).
    PlaneBlocked,
    /// An overlay candidate after the first [`MAX_OVERLAY_CANDIDATES`] tried ones.
    OverlayLimit,
}

/// The most overlay candidates of an output's frame (ADR-028 decision 5).
pub(crate) const MAX_OVERLAY_CANDIDATES: usize = 4;

/// The cursor decision of a frame (m5a-tables 2.1).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) struct CursorWish {
    pub(crate) path: CursorPath,
    pub(crate) reason: CursorReason,
}

/// How the cursor is wished to show.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorPath {
    /// Not at all: no plane, no tile.
    Hidden,
    /// Drawn in the cursor tile and composited.
    Composited,
    /// On the cursor plane; drawn in the tile only if the plane is not taken.
    Plane,
}

/// Why the cursor takes its path (m5a-tables 2.1 and 2.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorReason {
    Hidden,
    /// `[cursor] plane = false`.
    Disabled,
    EmbeddedCapture,
    Effect,
    /// The output's encode does not blend in code space.
    HdrOutput,
    /// The output's frames are shown through a LUT, and the cursor has no pixels that went
    /// through it.
    Corrected,
    /// The cursor plane's format (`ARGB8888 + Linear`) or blend mode (`Pre-multiplied` or
    /// default) was not verified for HDR10 pre-encoded pixels.
    HdrPlaneUnverified,
    Transform,
    NoPlane,
    /// The output rests from the plane after refusals.
    Resting(NotTakenAt),
    Misfit(CursorMisfit),
    Plane,
}

/// Why the cursor's image does not fit the cursor plane (m5a-tables 2.2).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorMisfit {
    SurfaceTree,
    Dmabuf,
    /// Not shm ARGB8888: Smithay copies only that into the cursor's buffer.
    Format,
    /// Its color state is not composition's identity (ADR-029 decision 27: a color-managed
    /// cursor, a straight α, representation metadata): the plane would show its values
    /// undecoded.
    Ineligible(ScanoutBlock),
    /// The cursor contains fractional alpha pixels (`1..=254`), which cannot be blended
    /// accurately in PQ code space on an HDR10 cursor plane.
    FractionalAlpha,
    /// The buffer, or the policy's picture, shows at another size than its own.
    Scaled,
    TooLarge,
}

/// The planes to try for an output's next frame. Each table's first matching row decides.
pub(crate) fn decide(output: &OutputFacts, frame: &FrameFacts) -> PlaneWish {
    let effect = output.encode.pq && frame.needs_cursor_composition();
    let mut cursor = if effect {
        cursor_fit(output, &frame.cursor)
    } else {
        cursor(output, frame)
    };
    if cursor.path == CursorPath::Plane && effect {
        cursor = CursorWish {
            path: CursorPath::Composited,
            reason: CursorReason::Effect,
        };
    }
    let on_plane = cursor.path == CursorPath::Plane;
    let joined = on_plane && joins(output, frame);
    let (scanout, primary, overlay) = scanout(output, frame, cursor.path, joined);
    PlaneWish {
        flags: PlaneFlags {
            primary,
            overlay,
            cursor: on_plane,
            skip_cursor_only_updates: on_plane && output.cursor_throttled,
        },
        scanout,
        cursor,
        joined,
    }
}

/// Whether a plain cursor on the cursor plane takes the policy's decoration with it: the
/// plane blends as composition does (not in PQ code values), and the picture of both fits.
fn joins(output: &OutputFacts, frame: &FrameFacts) -> bool {
    let size = frame.cursor_decoration.and_then(|d| d.joined_size);
    output.encode.blends_in_code_space
        && size
            .zip(output.cursor_plane)
            .is_some_and(|(size, plane)| fits(size, plane))
}

/// Whether the cursor plane would take the plain cursor and the policy's that decorates it as
/// one picture ([`PlaneWish::joined`]): asked before the picture is made, and encoded.
pub(crate) fn can_join_cursors(output: &OutputFacts, frame: &FrameFacts) -> bool {
    joins(output, frame) && cursor_fit(output, &frame.cursor).path == CursorPath::Plane
}

/// m5a-tables 1.2 (with its row 7a, the policy's cursors) and 1.3, with whether the primary
/// and the overlay planes are allowed.
fn scanout(
    output: &OutputFacts,
    frame: &FrameFacts,
    cursor_path: CursorPath,
    joined: bool,
) -> (ScanoutWish, bool, bool) {
    use ScanoutReason as R;
    let hdr10_mode = !output.encode.code_values_pass_through
        && output.encode.pq
        && output.depth == Depth::Bits10;
    let sdr10_mode = output.encode.code_values_pass_through && output.depth == Depth::Bits10;
    let deep_mode = (hdr10_mode && output.settings.hdr10) || (sdr10_mode && output.settings.rgb10);
    // The rows that stop both planes, but the lock, in their order.
    let stop = if !output.settings.direct {
        Some(R::Disabled)
    } else if output.capture != Capture::None {
        Some(R::Capture)
    } else if output.indicator {
        Some(R::Indicator)
    } else {
        None
    };
    let encode_stop = if !output.encode.code_values_pass_through {
        if hdr10_mode && output.settings.hdr10 {
            None
        } else {
            Some(R::Encode(EncodeBlock::Hdr))
        }
    } else if output.lut.is_some() {
        Some(R::Encode(EncodeBlock::Corrected))
    } else if output.depth == Depth::Bits10 {
        if output.settings.rgb10 {
            None
        } else {
            Some(R::Encode(EncodeBlock::Depth10))
        }
    } else {
        None
    }
    .or_else(|| {
        if frame.framebuffer_effect {
            Some(R::FramebufferEffect)
        } else if frame.post_pass {
            Some(R::PostPass)
        } else if deep_mode && cursor_path == CursorPath::Composited {
            Some(R::SoftwareCursor)
        } else {
            None
        }
    });
    // The policy's cursor in the tile stops the primary plane only, after the rows that stop both.
    let decoration_stop =
        (frame.composites_policy_cursor(cursor_path, joined)).then_some(R::CursorDecoration);
    // The lock stops the overlay planes at its row and narrows the primary plane to the
    // lock surface, which the rows after it stop like any other.
    let primary = stop
        .or(encode_stop)
        .or(decoration_stop)
        .unwrap_or(if output.locked {
            R::Locked
        } else if frame.primary_candidate.is_none() {
            R::NoCandidate
        } else {
            R::Allowed
        });
    let overlay = stop
        .or(output.locked.then_some(R::Locked))
        .or(encode_stop)
        .unwrap_or(if !output.settings.overlay || deep_mode {
            R::OverlayDisabled
        } else if frame.overlay_candidates.is_empty() {
            R::NoCandidate
        } else {
            R::Allowed
        });

    let primary_allowed = matches!(primary, R::Locked | R::NoCandidate | R::Allowed);
    let overlay_on = matches!(overlay, R::NoCandidate | R::Allowed);
    let primary_candidate = frame
        .primary_candidate
        .map(|source| verdict(source, output.locked, primary_allowed));
    // Smithay tries the primary plane for the last element left whatever its kind, so the
    // flag alone keeps any other element off it.
    let primary_on = primary_candidate == Some(Candidate::Try);
    let mut tried = 0;
    let overlay_candidates = frame
        .overlay_candidates
        .iter()
        .map(|&source| match verdict(source, output.locked, overlay_on) {
            Candidate::Try if tried == MAX_OVERLAY_CANDIDATES => {
                Candidate::Not(CandidateReason::OverlayLimit)
            }
            Candidate::Try => {
                tried += 1;
                Candidate::Try
            }
            not => not,
        })
        .collect();
    let wish = ScanoutWish {
        primary,
        overlay,
        primary_candidate,
        overlay_candidates,
    };
    (wish, primary_on, overlay_on)
}

/// m5a-tables 1.3 for one candidate on a plane, but the overlay planes' limit.
fn verdict(source: SourceFacts, locked: bool, plane_allowed: bool) -> Candidate {
    use CandidateReason::*;
    let not = match source.buffer {
        SourceBuffer::NotDmabuf => NotDmabuf,
        _ if !source.visual_identity => Effect,
        _ if source.uses_layer => Layer,
        SourceBuffer::Dmabuf(ScanoutEligibility::Ineligible(block)) => Ineligible(block),
        _ if locked && !source.lock_surface => Locked,
        _ if !plane_allowed => PlaneBlocked,
        _ => return Candidate::Try,
    };
    Candidate::Not(not)
}

/// m5a-tables 2.1: the plane of a cursor that fits it, if its pixels are what the output shows.
fn cursor(output: &OutputFacts, frame: &FrameFacts) -> CursorWish {
    let fit = cursor_fit(output, &frame.cursor);
    if fit.path != CursorPath::Plane {
        return fit;
    }
    let reason = if output.lut.is_some() && !frame.cursor_corrected {
        CursorReason::Corrected
    } else if !output.encode.blends_in_code_space && !frame.cursor.has_binary_alpha() {
        CursorReason::Misfit(CursorMisfit::FractionalAlpha)
    } else {
        return fit;
    };
    CursorWish {
        path: CursorPath::Composited,
        reason,
    }
}

/// Whether the cursor plane would take the cursor with pixels of their own, encoded as the
/// output's (HDR10 or through its LUT): asked before any client pixels are copied.
pub(crate) fn can_encode_cursor(output: &OutputFacts, frame: &FrameFacts) -> bool {
    let encodes = output.lut.is_some() || (output.encode.pq && !frame.needs_cursor_composition());
    encodes && cursor_fit(output, &frame.cursor).path == CursorPath::Plane
}

/// The rows of m5a-tables 2.1 and 2.2 but the pixels' own: whether the cursor plane would take
/// the cursor.
fn cursor_fit(output: &OutputFacts, cursor: &CursorFacts) -> CursorWish {
    let composited = |reason| CursorWish {
        path: CursorPath::Composited,
        reason,
    };
    if *cursor == CursorFacts::Hidden {
        return CursorWish {
            path: CursorPath::Hidden,
            reason: CursorReason::Hidden,
        };
    }
    if !output.settings.cursor_plane {
        return composited(CursorReason::Disabled);
    }
    if output.capture == Capture::Embedded {
        return composited(CursorReason::EmbeddedCapture);
    }
    let hdr_cursor = !output.encode.blends_in_code_space;
    // A picture of the policy's has soft edges and a brightness of its own, which only
    // composition applies: it never takes the HDR cursor plane's pre-encoded path.
    let pre_encodes = !matches!(cursor, CursorFacts::Policy { .. })
        && output.encode.pq
        && output.depth == Depth::Bits10
        && output.settings.hdr_cursor_plane;
    if hdr_cursor && !pre_encodes {
        return composited(CursorReason::HdrOutput);
    }
    if output.transform != Transform::Normal {
        return composited(CursorReason::Transform);
    }
    let Some(plane) = output.cursor_plane else {
        return composited(CursorReason::NoPlane);
    };
    if hdr_cursor && !output.cursor_plane_hdr_verified {
        return composited(CursorReason::HdrPlaneUnverified);
    }
    if let Some(at) = output.cursor_rest {
        return composited(CursorReason::Resting(at));
    }
    if let Some(misfit) = misfit(cursor, plane) {
        return composited(CursorReason::Misfit(misfit));
    }
    CursorWish {
        path: CursorPath::Plane,
        reason: CursorReason::Plane,
    }
}

/// Whether a picture of `size` fits a cursor plane of `plane` at most.
fn fits(size: Size<i32, OutputPhysical>, plane: Size<i32, OutputPhysical>) -> bool {
    size.w() <= plane.w() && size.h() <= plane.h()
}

/// m5a-tables 2.2: why a shown cursor does not fit a cursor plane of `plane` at most.
fn misfit(cursor: &CursorFacts, plane: Size<i32, OutputPhysical>) -> Option<CursorMisfit> {
    let larger = |size| !fits(size, plane);
    match *cursor {
        CursorFacts::Hidden => None,
        CursorFacts::Policy {
            picture_size,
            shown_size,
        } => {
            if picture_size != shown_size {
                Some(CursorMisfit::Scaled)
            } else {
                larger(picture_size).then_some(CursorMisfit::TooLarge)
            }
        }
        CursorFacts::Theme { size, .. } => larger(size).then_some(CursorMisfit::TooLarge),
        CursorFacts::Surface {
            tree,
            buffer,
            color,
            buffer_size,
            shown_size,
            ..
        } => {
            if tree {
                Some(CursorMisfit::SurfaceTree)
            } else if buffer == CursorBuffer::Dmabuf {
                Some(CursorMisfit::Dmabuf)
            } else if buffer == CursorBuffer::ShmOther {
                Some(CursorMisfit::Format)
            } else if let ScanoutEligibility::Ineligible(block) = color {
                Some(CursorMisfit::Ineligible(block))
            } else if buffer_size != shown_size {
                Some(CursorMisfit::Scaled)
            } else {
                larger(buffer_size).then_some(CursorMisfit::TooLarge)
            }
        }
    }
}

#[cfg(test)]
mod tests;

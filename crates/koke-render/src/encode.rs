// SPDX-License-Identifier: GPL-3.0-or-later
//! The targets a frame's scene is encoded into besides the output's own (ADR-010 decision
//! 8): a capture's buffer, imported ([`RenderTarget`]) or the compositor's own image that is
//! read back to host memory ([`CaptureImage`]), each with its own damage, color and cursor.
//! A frame encodes them in its one submission ([`FrameRecorder::finish_with`]); without a
//! frame, the scene as it is ([`Renderer::encode_scene`]).
//!
//! [`FrameRecorder::finish_with`]: crate::FrameRecorder::finish_with
//! [`Renderer::encode_scene`]: crate::Renderer::encode_scene

use koke_color::EncodePlan;
use koke_geom::{Framebuffer, Rect, Size};
use koke_gpu::{FormatTable, Fourcc, HostReadback, Image, Input, RenderFence, Target};

use crate::frame::EncodeDamage;
use crate::scene::{EncodeFormat, RenderTarget};

/// A packed RGB image the compositor encodes a capture into and reads back to host memory (the
/// shm path of a capture, ADR-010 decision 12; census category CaptureBuffer). Cheap to
/// clone: the clones are the same image.
#[derive(Clone, Debug)]
pub struct CaptureImage {
    image: Image,
    size: Size<i32, Framebuffer>,
    format: Fourcc,
    encode_format: EncodeFormat,
}

impl CaptureImage {
    pub(crate) fn new(
        image: Image,
        size: Size<i32, Framebuffer>,
        format: Fourcc,
        encode_format: EncodeFormat,
    ) -> Self {
        Self {
            image,
            size,
            format,
            encode_format,
        }
    }

    /// The size in pixels.
    pub fn size(&self) -> Size<i32, Framebuffer> {
        self.size
    }

    /// The pixel format (its bytes as the shm format of the same fourcc lays them out).
    pub fn format(&self) -> Fourcc {
        self.format
    }

    /// The bytes of a row of pixels.
    pub fn row_bytes(&self) -> u32 {
        self.size.w().unsigned_abs() * 4
    }
}

/// Where an encode writes.
#[derive(Copy, Clone, Debug)]
pub enum EncodeDest<'a> {
    /// An imported buffer (a client's dmabuf).
    Target(&'a RenderTarget),
    /// The compositor's own image, read back afterwards.
    Image(&'a CaptureImage),
}

impl<'a> EncodeDest<'a> {
    /// The size in pixels.
    pub fn size(&self) -> Size<i32, Framebuffer> {
        match self {
            Self::Target(t) => t.size(),
            Self::Image(i) => i.size(),
        }
    }

    pub(crate) fn encode_format(&self) -> EncodeFormat {
        match self {
            Self::Target(t) => t.encode_format(),
            Self::Image(i) => i.encode_format,
        }
    }

    /// True for X formats (alpha 1).
    pub(crate) fn opaque(&self) -> bool {
        FormatTable::is_opaque(match self {
            Self::Target(t) => t.format(),
            Self::Image(i) => i.format,
        })
    }

    pub(crate) fn target(&self) -> Target<'a> {
        match *self {
            Self::Target(t) => Target::Foreign(t.image()),
            Self::Image(i) => Target::Image(&i.image),
        }
    }

    /// The imported buffer it writes, if it is one.
    pub(crate) fn foreign(&self) -> Option<&'a koke_gpu::ForeignImage> {
        match *self {
            Self::Target(t) => Some(t.image()),
            Self::Image(_) => None,
        }
    }

    pub(crate) fn input(&self) -> Input<'a> {
        match *self {
            Self::Target(t) => Input::Foreign(t.image()),
            Self::Image(i) => Input::Image(&i.image),
        }
    }
}

/// A cursor an encode shows: the scene's cursor tile over the cursor's region (ADR-010
/// decision 7). A frame's own cursor is [`FrameRecorder::cursor`]; the one a scene's tile
/// holds from earlier frames is [`SceneBuffer::cursor`]. An encode given a cursor that is
/// neither (the cursor moved since it was taken) shows none.
///
/// [`FrameRecorder::cursor`]: crate::FrameRecorder::cursor
/// [`SceneBuffer::cursor`]: crate::SceneBuffer::cursor
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct CursorDraw {
    region: Rect<i32, Framebuffer>,
}

impl CursorDraw {
    pub(crate) fn new(region: Rect<i32, Framebuffer>) -> Self {
        Self { region }
    }

    /// The cursor's region of the scene.
    pub fn region(&self) -> Rect<i32, Framebuffer> {
        self.region
    }
}

/// One encode of the scene into a target of its size.
#[derive(Clone, Debug)]
pub struct EncodeTarget<'a> {
    /// Where it writes.
    pub dest: EncodeDest<'a>,
    /// What it writes; the rest of the target keeps its contents.
    pub damage: EncodeDamage,
    /// An HDR stream uses the output's PQ plan. An SDR capture is clipped (ADR-010 decision 8),
    /// or tone mapped with `OutputColor::SdrToneMapped`'s while it shows HDR content
    /// (ADR-029 decision 25; SDR white then drops to 243 at 8 bits).
    pub color: EncodePlan,
    /// The cursor it shows, if any.
    pub cursor: Option<CursorDraw>,
    /// The part of the target copied to host memory once it is written (clipped to the
    /// target); `None` for none.
    pub readback: Option<Rect<i32, Framebuffer>>,
}

/// A submission that encoded into targets.
#[derive(Debug)]
pub struct Encoded {
    /// Its completion.
    pub fence: RenderFence,
    /// The readback of each target that asked for one, in the order of the targets
    /// (`None` for the others, for a readback that lay outside its target, and for a
    /// refused target).
    pub readbacks: Vec<Option<HostReadback>>,
    /// Whether each target was refused, in the order of the targets: a capture's imported
    /// buffer whose buffer object the submission also uses through another import (the
    /// frame samples it, or an earlier target writes it; `koke_gpu`'s `AliasedImport`) is
    /// not written, and the rest of the submission goes on (CP-M3-1b's E1-02).
    pub refused: Vec<bool>,
    /// The pipelines of the users' draws the submission drew (G5's trial and watch, J-7397):
    /// each effect's user draw and each fill that the frame's common budget let draw, each
    /// once; empty for a submission without a frame. A draw the budget refused, one that
    /// shades no pixel, and a fill that only keeps or clears its target are not in it.
    pub user_drawn: Vec<crate::UserDrawKey>,
}

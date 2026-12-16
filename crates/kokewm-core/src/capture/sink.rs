// SPDX-License-Identifier: GPL-3.0-or-later
//! The sinks' side of the capture engine (ADR-010 decision 1): what a sink wants drawn and
//! how a drawn frame is handed to it. The trait belongs to the engine, its user; the app
//! implements it for each kind of sink (an image-copy session; later a PipeWire stream and a
//! one-shot screenshot).

use koke_geom::{Framebuffer, Rect, Size};
use koke_time::MonoTime;

/// How a capture shows the cursor (ADR-010 decision 7).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum CursorMode {
    /// Not at all.
    Hidden,
    /// Drawn into the frame: the capture's encode reads the output's cursor tile.
    Embedded,
    /// Beside the frame (a cursor session, PipeWire's cursor metadata): the frame shows no
    /// cursor.
    Metadata,
}

impl CursorMode {
    /// Whether the frame's encode reads the cursor tile.
    pub(crate) fn embeds(self) -> bool {
        self == Self::Embedded
    }
}

/// What a sink wants drawn into its next frame.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SinkRequest<T> {
    /// Where to draw: the sink's own kind of target.
    pub(crate) target: T,
    /// The target's size, which must be the source's.
    pub(crate) size: Size<i32, Framebuffer>,
    /// How this frame shows the cursor: the sink's mode, or a mode of this frame alone (a
    /// screen cast that tells the cursor as metadata may ask for a frame that embeds it).
    pub(crate) cursor: CursorMode,
    /// What the sink wants drawn whatever changed in the source (the parts of its target
    /// its reader changed: an image-copy client's buffer damage).
    pub(crate) damage: Vec<Rect<i32, Framebuffer>>,
}

/// A frame drawn for a sink, whose GPU work has completed.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CapturedFrame {
    /// What changed in the source since the sink's previous frame (all of it for its
    /// first): what the frame tells its reader changed.
    pub(crate) damage: Vec<Rect<i32, Framebuffer>>,
    /// When the frame's contents were shown (or drawn, for a frame of no output's).
    pub(crate) presented: MonoTime,
}

/// A sink of captured frames.
pub(crate) trait FrameSink {
    /// The sink's kind of target.
    type Target;

    /// What the sink wants drawn into its next frame at `now`; `None` while it wants none.
    fn wants(&self, now: MonoTime) -> Option<SinkRequest<Self::Target>>;

    /// Hands the sink its frame, drawn as it last wanted. An error ends the frame (the sink
    /// reports it to its reader).
    fn deliver(&mut self, frame: CapturedFrame) -> Result<(), SinkError>;
}

/// A sink could not take its frame.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SinkError {
    /// It wanted no frame (it was delivered one it did not ask for).
    #[error("the sink wanted no frame")]
    Unwanted,
}

#[cfg(test)]
mod tests {
    use super::CursorMode;

    #[test]
    fn only_an_embedded_cursor_reads_the_tile() {
        let modes = [
            CursorMode::Hidden,
            CursorMode::Embedded,
            CursorMode::Metadata,
        ];
        assert_eq!(modes.map(CursorMode::embeds), [false, true, false]);
    }
}

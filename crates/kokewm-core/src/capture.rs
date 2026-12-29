// SPDX-License-Identifier: GPL-3.0-or-later
//! The capture engine's pure part (ADR-010 decision 1): when each sink takes a frame
//! ([`CaptureScheduler`]), what changed in a scene since a sink's last frame
//! ([`CaptureHistory`]), the targets a stream draws into and waits for its reader to return
//! ([`BufferRing`]), who a capture is for ([`Audience`]), what a picture was
//! taken of ([`PictureOf`]), and the sinks' trait ([`FrameSink`]), which the app implements. It
//! neither draws (the renderer does) nor speaks a protocol (the app does): the keys of the
//! sources, the readers' fences and the sinks' targets are type parameters.

mod audience;
mod history;
mod ring;
mod schedule;
mod sink;
mod subject;

pub(crate) use audience::{Audience, HideFrom};
pub(crate) use history::{CaptureHistory, ScenePoint, bounding_box};
pub(crate) use ring::{BufferRing, Lease};
pub(crate) use schedule::{CaptureScheduler, Due, Pacing, SinkId};
pub(crate) use sink::{CapturedFrame, CursorMode, FrameSink, SinkError, SinkRequest};
pub(crate) use subject::{AllNames, Names, PictureOf, SharedNames, Subject, TextUnder};

// SPDX-License-Identifier: GPL-3.0-or-later
//! The nested backend: facts about kokeWM's toplevel window in a host Wayland compositor,
//! handing host-accepted dmabufs to the host, and the host seat's input.
//!
//! Host events become [`HostEvent`]s, and the pure `driver::NestedOutputDriver` turns them
//! into decisions. The host seat's input becomes kokeWM's `InputEvent`s
//! (`host_input::HostInput`), queued apart for the app. This module knows neither
//! Smithay's renderers nor kokeWM's own output scale policy (the app layer owns it).

pub(crate) mod driver;
pub(crate) mod formats;
pub(crate) mod geometry;
pub(crate) mod host;
pub(crate) mod host_input;
pub(crate) mod probe;
pub(crate) mod window;

use std::time::Duration;

use koke_geom::{OutputLogical, Scale120, Size};
use smithay::backend::allocator::dmabuf::Dmabuf;
use smithay::utils::{Buffer as BufferCoords, Rectangle};

use window::CommitPlan;

/// The host surface as seen by the presenter (`FakeHostSurface` in tests).
pub(crate) trait HostSurface {
    /// Registers `buf` as a host `wl_buffer` (`create_immed`). Only format and modifier
    /// pairs accepted by the start-up probe are sent; any other is
    /// `Err(HostError::UnprobedFormat)` and never reaches the host.
    fn register_buffer(&mut self, buf: &Dmabuf) -> Result<HostBufferId, HostError>;
    /// Destroys the host `wl_buffer`.
    fn unregister_buffer(&mut self, id: HostBufferId);
    /// attach → damage_buffer → viewport destination → frame → ack (if any) → commit.
    fn commit_buffer(&mut self, id: HostBufferId, c: &HostCommit<'_>) -> Result<(), HostError>;
    /// A commit without a buffer: requests a frame callback and carries the ack of a
    /// state-only configure, if any.
    fn commit_without_buffer(&mut self, ack: Option<u32>) -> Result<(), HostError>;
}

/// A buffer registered with the host, issued by the [`HostSurface`] implementation.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct HostBufferId(pub(crate) u32);

/// A host `wl_output`, by its registry name.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct HostOutputKey(pub(crate) u32);

/// What a buffer commit carries besides the buffer.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HostCommit<'a> {
    /// The damaged parts of the buffer.
    pub(crate) damage: &'a [Rectangle<i32, BufferCoords>],
    /// The ack and viewport destination of the commit.
    pub(crate) plan: CommitPlan,
}

/// A fact reported by the host.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HostEvent {
    /// An `xdg_toplevel.configure` size, completed by its `xdg_surface.configure`.
    Configure {
        serial: u32,
        width: i32,
        height: i32,
    },
    /// A `wp_fractional_scale_v1.preferred_scale`. Integer scales are never used.
    PreferredScale(Scale120),
    /// The surface entered a bound host output (visibility only).
    Entered { output: HostOutputKey },
    /// The surface left a host output; also synthesized when an entered output's global
    /// is removed.
    Left { output: HostOutputKey },
    /// The frame callback of the latest commit is done. Older callbacks are ignored.
    FrameDone,
    /// The host released a buffer.
    Released(HostBufferId),
    /// The host asked to close the window.
    CloseRequested,
}

/// What the host told of one of kokeWM's buffer commits (wp_presentation, when the host's
/// presentation clock is CLOCK_MONOTONIC), by the commit's number (`host::LatestCommit`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum HostPresentation {
    /// It showed.
    Presented {
        commit: u64,
        /// When, in CLOCK_MONOTONIC.
        time: Duration,
        /// The host output's refresh (zero when unknown).
        refresh: Duration,
        /// The host output's refresh counter.
        seq: u64,
        /// The `wp_presentation_feedback.kind` flags.
        flags: u32,
    },
    /// It never showed.
    Discarded { commit: u64 },
}

/// The toplevel window kokeWM opens on the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NestedWindowConfig {
    pub(crate) title: String,
    pub(crate) app_id: String,
    /// The size before the first non-zero configure.
    pub(crate) initial: Size<i32, OutputLogical>,
    /// Requests server-side decorations when the host has xdg-decoration.
    pub(crate) request_ssd: bool,
}

/// A failure of the host connection.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HostError {
    /// The host lacks a required global.
    #[error("the host compositor lacks the required global {0}")]
    MissingGlobal(&'static str),
    /// No dmabuf format and modifier is both accepted by the host and renderable.
    #[error("no dmabuf format is shared by the host ({host}) and the renderer ({renderer})")]
    NoCommonFormat { host: String, renderer: String },
    /// The buffer's format and modifier were not accepted by the start-up probe.
    #[error("the buffer's format and modifier were not accepted by the host probe")]
    UnprobedFormat,
    /// The host answered a buffer's registration (`create_immed`) with `failed`: the
    /// `wl_buffer` is invalid, and the frames attached with it never show. The host is lost.
    #[error("the host failed to import {0:?}")]
    ImportFailed(HostBufferId),
    /// A commit names a buffer that is not registered with the host (never, or no longer).
    #[error("{0:?} is not registered with the host")]
    UnknownBuffer(HostBufferId),
    /// Dispatching host events failed.
    #[error("host protocol error: {0}")]
    Protocol(#[from] wayland_client::DispatchError),
    /// The connection to the host is lost.
    #[error("lost the host connection: {0}")]
    Lost(#[from] wayland_client::backend::WaylandError),
    /// An I/O error, including a failed connection to the host.
    #[error("host I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// The host did not answer a start-up roundtrip within this time.
    #[error("the host did not answer within {0:?}")]
    Unanswered(Duration),
}

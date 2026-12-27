// SPDX-License-Identifier: GPL-3.0-or-later
//! kokeWM's PipeWire video streams (m3-plan 3 の 18, 4.4; ADR-007's adapter): an adapter
//! that puts kokeWM's buffers and its format negotiation on PipeWire's video streams.
//!
//! The app names the daemon's socket ([`PipeWireRemote`]; koke-pipewire never looks for
//! one) and runs the connection on its own loop ([`PipeWire::fd`], [`PipeWire::dispatch`]).
//! A [`VideoStream`] offers the app's formats as DRM codes and modifiers
//! ([`StreamOffer`]: dmabufs with their modifier left to the producer, then memfds), makes
//! its buffers' memory through the app's [`BufferAllocator`], and carries the frames the
//! app queues with their sequence, time, damage and transform, and, for a consumer that
//! draws the cursor itself, the cursor ([`CursorMeta`]). When a new offer is made is
//! the app's to pace ([`Debounce`]). PipeWire's types and errors stay inside; the raw
//! buffers are touched in one audited module (`spa_fill`, ADR-014).
#![warn(missing_docs)]
// The FFI module `spa_fill` is the only one that may hold unsafe (ADR-014, M3-0 addendum 2):
// each unsafe block one operation, with its SAFETY.
#![deny(
    unsafe_op_in_unsafe_fn,
    clippy::undocumented_unsafe_blocks,
    clippy::multiple_unsafe_ops_per_block
)]

mod alloc;
mod cursor;
mod debounce;
mod error;
mod format;
mod remote;
#[allow(unsafe_code)]
mod spa_fill;
mod stream;
#[cfg(feature = "testing")]
pub mod testing;

pub use alloc::{AllocError, BufferAllocator, BufferMemory, Plane};
pub use cursor::{CURSOR_SIZE_MAX, CursorBitmap, CursorMeta};
pub use debounce::{Debounce, LONGEST, QUIET};
pub use error::StreamError;
pub use format::{
    ABGR8888, ARGB8888, FormatOffer, Memory, SizeRange, StreamOffer, VideoFormat, XBGR8888,
    XRGB8888, XRGB2101010,
};
pub use remote::{PipeWireRemote, RemoteError};
pub use stream::{ClientConfig, FrameMeta, PipeWire, StreamEvent, VideoStream};

/// A buffer of a stream; never the same for two buffers of one stream.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BufferId(u64);

impl BufferId {
    /// The id as a number (for logs).
    pub fn get(self) -> u64 {
        self.0
    }

    /// The buffer numbered `n` (a test's fake stream's).
    #[cfg(feature = "testing")]
    pub fn from_raw(n: u64) -> Self {
        Self(n)
    }
}

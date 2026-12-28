// SPDX-License-Identifier: GPL-3.0-or-later
//! How many screen casts run at once and how much memory their buffers take together: any
//! program the session's bus lets in may ask for them, and the desktop goes on beside them.
//!
//! - Two 4K monitors and six windows as large fit (127 MiB of buffers each), and so do the
//!   most virtual monitors of the largest size.
//! - The count is checked as a cast starts, which fails then; the memory once its consumer took a
//!   format, before a buffer of it is made: the cast that takes more than is left ends, and
//!   no other. A stream whose buffers are made again may have those before for a moment too.
//! - The count bounds what a cast has beside its buffers (the image a memfd's frames are read
//!   back from, the offscreen its black is drawn on).

use koke_dbus::mutter::CastId;

use super::Screencast;

/// How many run at once.
pub(super) const MOST: usize = 16;
/// How many bytes the buffers of all take.
pub(super) const MEMORY: u64 = 1 << 30;

impl Screencast {
    /// Whether one more cast can start (a WARN if not).
    pub(super) fn has_room(&self) -> bool {
        let room = self.casts.len() < MOST;
        if !room {
            tracing::warn!(running = MOST, "one more screen cast is refused");
        }
        room
    }

    /// Whether the buffers of the format the consumer of the cast `id` took fit beside the other
    /// casts' (a WARN if not).
    pub(super) fn fits(&self, id: CastId) -> bool {
        let mut casts = self.casts.iter();
        let Some(cast) = casts.find(|cast| cast.id == id) else {
            return true;
        };
        let wants = cast.sink.buffer_bytes();
        let others = self.casts.iter().filter(|cast| cast.id != id);
        let taken: u64 = others.map(|cast| cast.sink.buffer_bytes()).sum();
        let fits = taken.saturating_add(wants) <= MEMORY;
        if !fits {
            tracing::warn!(
                cast = id.get(),
                wants,
                taken,
                most = MEMORY,
                "a screen cast's buffers do not fit beside the others'"
            );
        }
        fits
    }
}

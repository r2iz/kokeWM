// SPDX-License-Identifier: GPL-3.0-or-later
//! How many screen casts run at once and how much memory their buffers take together: any
//! program the session's bus lets in may ask for them, and the desktop goes on beside them.
//!
//! - Two 4K monitors and six windows as large fit (127 MiB of buffers each), and so do the
//!   most virtual monitors of the largest size.
//! - The count is checked as a cast starts, which fails then; the memory as its consumer takes a
//!   format, before a buffer of it is made: the cast has it [set aside](Share::take) until its
//!   consumer takes another, gives the format up, or it ends. The one that wants more than is
//!   left ends, and no other. A stream whose buffers are made again may have those before for a
//!   moment too.
//! - The count bounds what a cast has beside its buffers (the image a memfd's frames are read
//!   back from, the offscreen its black is drawn on).

use std::cell::Cell;
use std::rc::Rc;

use koke_pipewire::AllocError;

use super::Screencast;

/// How many run at once.
pub(super) const MOST: usize = 16;
/// How many bytes the buffers of all take.
pub(super) const MEMORY: u64 = 1 << 30;

/// What is left of [`MEMORY`].
pub(super) struct Budget(Rc<Cell<u64>>);

impl Budget {
    pub(super) fn new() -> Self {
        Self(Rc::new(Cell::new(MEMORY)))
    }

    /// Nothing yet, for one cast.
    pub(super) fn share(&self) -> Share {
        Share {
            left: Rc::clone(&self.0),
            taken: 0,
        }
    }
}

/// What one cast has set aside of the [`Budget`], which has it back once this is dropped.
pub(crate) struct Share {
    left: Rc<Cell<u64>>,
    taken: u64,
}

impl Share {
    /// Sets `bytes` aside in place of what it has, which it keeps if there is not as much (a
    /// WARN).
    pub(super) fn take(&mut self, bytes: u64) -> Result<(), AllocError> {
        let left = self.left.get() + self.taken;
        let Some(rest) = left.checked_sub(bytes) else {
            tracing::warn!(
                bytes,
                left,
                "a cast's buffers do not fit beside the others'"
            );
            return Err(AllocError("its buffers would take too much memory".into()));
        };
        self.left.set(rest);
        self.taken = bytes;
        Ok(())
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.left.set(self.left.get() + self.taken);
    }
}

impl Screencast {
    /// Whether one more cast can start (a WARN if not).
    pub(super) fn has_room(&self) -> bool {
        let room = self.casts.len() < MOST;
        if !room {
            tracing::warn!(running = MOST, "one more screen cast is refused");
        }
        room
    }
}

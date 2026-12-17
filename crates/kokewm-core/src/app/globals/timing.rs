// SPDX-License-Identifier: GPL-3.0-or-later
//! When clients' content shows: wp_presentation (in CLOCK_MONOTONIC, the clock of kokeWM's
//! times), wp_fifo_manager_v1 and wp_commit_timing_manager_v1. Smithay holds back the
//! commits that wait for a fifo barrier or a timestamp (managed mode); `app::frame_callbacks`
//! clears what holds them, and `app::presentation` tells the feedback. And at what refresh:
//! wp_content_type_manager_v1, whose `game` the VRR policy reads of a focused window
//! (`app::vrr`; Smithay keeps each surface's content type in its cached state).

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::commit_timing::CommitTimingManagerState;
use smithay::wayland::content_type::ContentTypeState;
use smithay::wayland::fifo::FifoManagerState;
use smithay::wayland::presentation::PresentationState;

use crate::app::State;
use crate::app::clock::MonotonicClock;

pub(crate) struct TimingGlobals {
    _presentation: PresentationState,
    _fifo: FifoManagerState,
    _commit_timing: CommitTimingManagerState,
    _content_type: ContentTypeState,
    _tearing: smithay::reexports::wayland_server::backend::GlobalId,
}

impl TimingGlobals {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            _presentation: PresentationState::new::<State>(display, MonotonicClock::ID),
            _fifo: FifoManagerState::new::<State>(display),
            _commit_timing: CommitTimingManagerState::new::<State>(display),
            _content_type: ContentTypeState::new::<State>(display),
            _tearing: crate::protocols::tearing_control::create_global::<State>(display),
        }
    }
}

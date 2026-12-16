// SPDX-License-Identifier: GPL-3.0-or-later
//! What a surface's color-representation-v1 metadata is to kokeWM (m5b-plan 4.2 and 4.8,
//! m5b-tables 2.5; ADR-029 decisions 18 and 21): the commit's `pixel_format` check against
//! what the surface will show, and the representation its applied commit left current.
//!
//! Each commit request is checked as it comes, before anything holds it (a pre-commit hook,
//! as `implicit_sync`'s): its pending values against the contents the surface shows once the
//! commit applies. Those are the buffer the commit attaches, else the one the last commit
//! with an attach attached, whether that commit applied already or still waits (for its
//! buffer's fence, a commit timer, a synchronized subsurface's parent): commits apply in the
//! order they came. A null attach, or none yet, shows nothing, which is not checked. So each
//! commit's attach is kept, by the family of its buffer's format (`PixelFamily`): a buffer
//! that is neither a dmabuf nor shm (a single-pixel buffer) is RGB.
//!
//! The applied representation is part of the surface's color plan (`surfaces`): a surface
//! is planned once it has a representation or a YCbCr buffer, whether or not it has a
//! color-management object.

use std::sync::{Mutex, PoisonError};

use smithay::backend::allocator::Buffer as _;
use smithay::reexports::wayland_server::protocol::wl_buffer::WlBuffer;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{
    BufferAssignment, SurfaceAttributes, add_post_commit_hook, add_pre_commit_hook, with_states,
};
use smithay::wayland::dmabuf::get_dmabuf;
use smithay::wayland::shm::{shm_format_to_fourcc, with_buffer_contents};

use super::surfaces::plan_represented_commit;
use crate::app::State;
use crate::protocols::color_representation::{ColorRepresentation, PixelFamily, verify_commit};

/// In a surface's data: the family of what its last commit request with an attach attached,
/// `None` for a null attach or before any.
#[derive(Debug, Default)]
struct Contents(Mutex<Option<PixelFamily>>);

impl State {
    /// Checks each commit of `surface` against what it will show (the `pixel_format` error),
    /// and plans its applied color once it has a representation or a YCbCr buffer (as a
    /// color-management object makes it planned: `surfaces`).
    pub(crate) fn follow_representation(surface: &WlSurface) {
        add_pre_commit_hook::<Self, _>(surface, |_, _, surface| {
            // A misfit ends the client: verify_commit posts the error.
            let _ = verify_commit(surface, committed_contents(surface));
        });
        add_post_commit_hook::<Self, _>(surface, |state, _, surface| {
            plan_represented_commit(surface, &state.census);
        });
    }
}

/// The family of what `surface` shows once the commit it is making applies, kept for its
/// later commits.
fn committed_contents(surface: &WlSurface) -> Option<PixelFamily> {
    let attached = with_states(surface, |states| {
        match &states
            .cached_state
            .get::<SurfaceAttributes>()
            .pending()
            .buffer
        {
            Some(BufferAssignment::NewBuffer(buffer)) => Some(Some(buffer.clone())),
            Some(BufferAssignment::Removed) => Some(None),
            None => None,
        }
    });
    let family = attached.map(|buffer| buffer.as_ref().map(family_of));
    with_states(surface, |states| {
        let contents = states.data_map.get_or_insert_threadsafe(Contents::default);
        let mut kept = contents.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(family) = family {
            *kept = family;
        }
        *kept
    })
}

/// The family of `buffer`'s pixel format.
fn family_of(buffer: &WlBuffer) -> PixelFamily {
    if let Ok(dmabuf) = get_dmabuf(buffer) {
        return PixelFamily::of(dmabuf.format().code);
    }
    with_buffer_contents(buffer, |_, _, data| shm_format_to_fourcc(data.format))
        .ok()
        .flatten()
        .map_or(PixelFamily::Rgb, PixelFamily::of)
}

/// The representation the commit `surface` is applying leaves current.
pub(crate) fn applied(surface: &WlSurface) -> ColorRepresentation {
    with_states(surface, |states| {
        *states.cached_state.get::<ColorRepresentation>().current()
    })
}

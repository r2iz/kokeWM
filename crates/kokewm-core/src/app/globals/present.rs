// SPDX-License-Identifier: GPL-3.0-or-later
//! The buffers clients present: wl_shm, zwp_linux_dmabuf_v1, the explicit sync of
//! dmabufs (wp_linux_drm_syncobj_manager_v1) and the alpha the surfaces' buffers are drawn
//! at (wp_alpha_modifier_v1: Smithay keeps it in the surfaces' cached state, which the
//! surface elements draw at and the scene reads; an alpha under 1 covers nothing and goes
//! on no plane: `elements::scene::PlacedSurface`), and wp_single_pixel_buffer_manager_v1,
//! whose buffers of one color the renderer fills without a texture. Their handlers are
//! `app::compositor`, `app::dmabuf` and `app::explicit_sync`.

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::alpha_modifier::AlphaModifierState;
use smithay::wayland::dmabuf::{DmabufGlobal, DmabufState};
use smithay::wayland::drm_syncobj::DrmSyncobjState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::single_pixel_buffer::SinglePixelBufferState;

use crate::app::State;

pub(crate) struct PresentGlobals {
    pub(crate) shm: ShmState,
    pub(crate) dmabuf: DmabufState,
    /// The dmabuf global, once the renderer's formats are known.
    pub(crate) dmabuf_global: Option<DmabufGlobal>,
    /// Explicit sync, once offered on a device that can wait for timeline points.
    pub(crate) syncobj: Option<DrmSyncobjState>,
    _alpha_modifier: AlphaModifierState,
    _single_pixel: SinglePixelBufferState,
}

impl PresentGlobals {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            shm: ShmState::new::<State>(display, []),
            dmabuf: DmabufState::new(),
            dmabuf_global: None,
            syncobj: None,
            _alpha_modifier: AlphaModifierState::new::<State>(display),
            _single_pixel: SinglePixelBufferState::new::<State>(display),
        }
    }
}

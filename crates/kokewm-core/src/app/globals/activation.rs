// SPDX-License-Identifier: GPL-3.0-or-later
//! Which window takes the keyboard when a client asks: xdg_activation_v1. Its handler and
//! kokeWM's rules (the token's deadline, the policy's answer, what waits) are
//! `app::activation`'s.

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::xdg_activation::XdgActivationState;

use crate::app::State;

pub(crate) struct ActivationGlobals {
    pub(crate) xdg_activation: XdgActivationState,
}

impl ActivationGlobals {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            xdg_activation: XdgActivationState::new::<State>(display),
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! What clients ask of the keyboard beyond the seat:
//! zwp_keyboard_shortcuts_inhibit_manager_v1, whose inhibitors the key routing honours
//! (`app::input::shortcuts`).

use smithay::reexports::wayland_server::DisplayHandle;
use smithay::wayland::keyboard_shortcuts_inhibit::KeyboardShortcutsInhibitState;

use crate::app::State;

pub(crate) struct KeyboardGlobals {
    pub(crate) shortcuts_inhibit: KeyboardShortcutsInhibitState,
}

impl KeyboardGlobals {
    pub(super) fn new(display: &DisplayHandle) -> Self {
        Self {
            shortcuts_inhibit: KeyboardShortcutsInhibitState::new::<State>(display),
        }
    }
}

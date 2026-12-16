// SPDX-License-Identifier: GPL-3.0-or-later
//! The keyboard shortcuts inhibitor (zwp_keyboard_shortcuts_inhibit_manager_v1; m2-plan 3.2,
//! stage 3 of the key routing): a client asks that kokeWM's shortcuts go to one of its
//! surfaces while that surface has the keyboard. Every inhibitor is granted at once (as sway
//! does); while the surface with the keyboard has an active one, only the emergency
//! combinations and the bindings flagged `when_inhibited` take keys from it. The emergency
//! Mod+Ctrl+Shift+Escape turns that inhibitor off, and on again (appendix A).
//!
//! A sandboxed client's inhibitor (a client of a security context: `app::security_context`)
//! is never made active, nor by the emergency combination: the global cannot be hidden from
//! it (Smithay's has no filter), and a sandbox must not take kokeWM's shortcuts (m3-plan R4;
//! ADR-017's carry-over to M3).

use smithay::reexports::wayland_server::Resource;
use smithay::wayland::keyboard_shortcuts_inhibit::{
    KeyboardShortcutsInhibitHandler, KeyboardShortcutsInhibitState, KeyboardShortcutsInhibitor,
    KeyboardShortcutsInhibitorSeat,
};

use crate::app::State;
use crate::app::client::sandbox_of;

impl KeyboardShortcutsInhibitHandler for State {
    fn keyboard_shortcuts_inhibit_state(&mut self) -> &mut KeyboardShortcutsInhibitState {
        &mut self.globals.keyboard.shortcuts_inhibit
    }

    fn new_inhibitor(&mut self, inhibitor: KeyboardShortcutsInhibitor) {
        if is_sandboxed(&inhibitor) {
            tracing::info!("a sandboxed client's shortcuts inhibitor is not made active");
            return;
        }
        tracing::debug!("a client inhibits the shortcuts");
        inhibitor.activate();
    }
}

/// Whether `inhibitor`'s client is sandboxed.
fn is_sandboxed(inhibitor: &KeyboardShortcutsInhibitor) -> bool {
    inhibitor
        .wl_surface()
        .client()
        .is_some_and(|client| sandbox_of(&client).is_some())
}

impl State {
    /// Whether the surface with the keyboard inhibits the shortcuts now.
    pub(super) fn shortcuts_inhibited(&self) -> bool {
        self.focused_inhibitor()
            .is_some_and(|inhibitor| inhibitor.is_active())
    }

    /// Turns the inhibitor of the surface with the keyboard off, or on again.
    pub(super) fn toggle_shortcuts_inhibit(&mut self) {
        let Some(inhibitor) = self.focused_inhibitor() else {
            tracing::info!("the focus inhibits no shortcuts: nothing to turn off");
            return;
        };
        if inhibitor.is_active() {
            tracing::info!("the shortcuts are kokeWM's again");
            inhibitor.inactivate();
        } else if is_sandboxed(&inhibitor) {
            tracing::info!("a sandboxed client's shortcuts inhibitor is never made active");
        } else {
            tracing::info!("the shortcuts go to the focus again");
            inhibitor.activate();
        }
    }

    /// The inhibitor of the surface with the keyboard, if it has one.
    fn focused_inhibitor(&self) -> Option<KeyboardShortcutsInhibitor> {
        let surface = self.seat.keyboard.current_focus()?;
        self.seat
            .seat
            .keyboard_shortcuts_inhibitor_for_surface(&surface)
    }
}

#[cfg(all(test, feature = "testkit"))]
mod tests;

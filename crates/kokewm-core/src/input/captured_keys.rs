// SPDX-License-Identifier: GPL-3.0-or-later
//! The user's keyboard while an input capture has it (ADR-042): which keys went down since,
//! and the modifiers they make, apart from the seat's, whose clients see none of it.

use smithay::input::keyboard::{Keycode, SerializedMods, xkb};

use super::own_keymap::compile;

/// The keys of one capture.
pub(crate) struct CapturedKeys {
    down: Vec<Keycode>,
    /// None when the seat's keymap did not compile: no modifiers are told then.
    state: Option<xkb::State>,
}

impl CapturedKeys {
    /// No key is down, on a keyboard with the keymap `text` whose locked modifiers and layout
    /// are `seat`'s.
    pub(crate) fn new(text: Option<&str>, seat: &SerializedMods) -> Self {
        let state = text.and_then(compile).map(|keymap| {
            let mut state = xkb::State::new(&keymap);
            state.update_mask(0, 0, seat.locked, 0, 0, seat.layout_effective);
            state
        });
        Self {
            down: Vec::new(),
            state,
        }
    }

    /// Key `code` goes down or up; false when it already was so, as for a key that is still
    /// held from before the capture.
    pub(crate) fn key(&mut self, code: Keycode, pressed: bool) -> bool {
        let at = self.down.iter().position(|&c| c == code);
        let direction = match (at, pressed) {
            (None, true) => {
                self.down.push(code);
                xkb::KeyDirection::Down
            }
            (Some(at), false) => {
                self.down.remove(at);
                xkb::KeyDirection::Up
            }
            _ => return false,
        };
        if let Some(state) = &mut self.state {
            state.update_key(code, direction);
        }
        true
    }

    /// The modifiers now.
    pub(crate) fn modifiers(&self) -> SerializedMods {
        let Some(state) = &self.state else {
            return SerializedMods::default();
        };
        SerializedMods {
            depressed: state.serialize_mods(xkb::STATE_MODS_DEPRESSED),
            latched: state.serialize_mods(xkb::STATE_MODS_LATCHED),
            locked: state.serialize_mods(xkb::STATE_MODS_LOCKED),
            layout_effective: state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE),
        }
    }
}

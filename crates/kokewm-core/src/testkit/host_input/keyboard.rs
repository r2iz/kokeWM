// SPDX-License-Identifier: GPL-3.0-or-later
//! The injector's keyboard: the plain `us` keymap it gives the host's virtual keyboard, and
//! an xkb state of that keymap, which says what the host must be told of the modifiers (the
//! host does not derive them from the keys) and which keys type a text.

use smithay::input::keyboard::xkb;

/// The difference between an evdev code and an xkb keycode.
const XKB_KEYCODE_OFFSET: u32 = 8;
/// The evdev code of the left Shift, which types the shifted characters.
const KEY_LEFTSHIFT: u32 = 42;

/// The modifiers of an xkb state, as `zwp_virtual_keyboard_v1.modifiers` takes them.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ModifierMasks {
    pub(crate) depressed: u32,
    pub(crate) latched: u32,
    pub(crate) locked: u32,
    pub(crate) group: u32,
}

/// The `us` keymap could not be compiled (no xkeyboard-config).
#[derive(Debug, thiserror::Error)]
#[error("cannot compile the us keymap")]
pub struct KeymapError;

/// A `us` keyboard and the keys it holds.
pub(crate) struct UsKeyboard {
    keymap: xkb::Keymap,
    state: xkb::State,
}

impl UsKeyboard {
    /// The `us` layout on a pc105 with xkbcommon's default rules, from the system's
    /// xkeyboard-config (not from the environment's `XKB_DEFAULT_*`), with no key held.
    pub(crate) fn new() -> Result<Self, KeymapError> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_ENVIRONMENT_NAMES);
        let keymap = xkb::Keymap::new_from_names(
            &context,
            "",
            "pc105",
            "us",
            "",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .ok_or(KeymapError)?;
        let state = xkb::State::new(&keymap);
        Ok(Self { keymap, state })
    }

    /// The keymap as the text a virtual keyboard hands over.
    pub(crate) fn keymap_text(&self) -> String {
        self.keymap.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1)
    }

    /// Releases every key: a new virtual keyboard holds none.
    pub(crate) fn reset(&mut self) {
        self.state = xkb::State::new(&self.keymap);
    }

    /// Presses or releases the key of evdev code `key`. Returns the modifiers when this
    /// changed them, which the host must then be told.
    pub(crate) fn key(&mut self, key: u32, pressed: bool) -> Option<ModifierMasks> {
        let direction = if pressed {
            xkb::KeyDirection::Down
        } else {
            xkb::KeyDirection::Up
        };
        let changed = self.state.update_key(keycode(key), direction);
        (changed & (xkb::STATE_MODS_EFFECTIVE | xkb::STATE_LAYOUT_EFFECTIVE) != 0)
            .then(|| self.modifiers())
    }

    /// The modifiers held now.
    pub(crate) fn modifiers(&self) -> ModifierMasks {
        ModifierMasks {
            depressed: self.state.serialize_mods(xkb::STATE_MODS_DEPRESSED),
            latched: self.state.serialize_mods(xkb::STATE_MODS_LATCHED),
            locked: self.state.serialize_mods(xkb::STATE_MODS_LOCKED),
            group: self.state.serialize_layout(xkb::STATE_LAYOUT_EFFECTIVE),
        }
    }

    /// The key (an evdev code) that types `c`, and whether Shift must be held for it; the
    /// lowest such key, unshifted if it can be. A line break is Return.
    pub(crate) fn key_for(&self, c: char) -> Option<(u32, bool)> {
        let wanted = if c == '\n' { '\r' } else { c };
        let plain = xkb::State::new(&self.keymap);
        let mut shifted = xkb::State::new(&self.keymap);
        shifted.update_key(keycode(KEY_LEFTSHIFT), xkb::KeyDirection::Down);
        let min = self.keymap.min_keycode().raw();
        let max = self.keymap.max_keycode().raw();
        [(&plain, false), (&shifted, true)]
            .into_iter()
            .find_map(|(state, shift)| {
                (min..=max)
                    .map(xkb::Keycode::new)
                    .find(|&code| char::from_u32(state.key_get_utf32(code)) == Some(wanted))
                    .map(|code| (code.raw() - XKB_KEYCODE_OFFSET, shift))
            })
    }

    /// The index of the modifier `name` in the keymap.
    #[cfg(test)]
    fn mod_index(&self, name: &str) -> u32 {
        self.keymap.mod_get_index(name)
    }
}

fn keycode(key: u32) -> xkb::Keycode {
    xkb::Keycode::new(key + XKB_KEYCODE_OFFSET)
}

#[cfg(test)]
mod tests {
    use super::{KEY_LEFTSHIFT, ModifierMasks, UsKeyboard};
    use crate::testkit::input_codes::{KEY_A, KEY_ENTER, KEY_LEFTMETA, KEY_Q};

    const KEY_1: u32 = 2;
    const KEY_SPACE: u32 = 57;

    #[test]
    fn the_keymap_is_a_whole_us_keymap() {
        let keyboard = UsKeyboard::new().expect("the us keymap");
        let text = keyboard.keymap_text();
        assert!(text.starts_with("xkb_keymap {"), "{}", &text[..40]);
        assert!(text.contains("xkb_symbols"));
    }

    #[test]
    fn a_text_is_typed_with_the_main_keys_and_shift() {
        let keyboard = UsKeyboard::new().expect("the us keymap");
        assert_eq!(keyboard.key_for('q'), Some((KEY_Q, false)));
        assert_eq!(keyboard.key_for('A'), Some((KEY_A, true)));
        assert_eq!(
            keyboard.key_for('1'),
            Some((KEY_1, false)),
            "not the keypad's"
        );
        assert_eq!(keyboard.key_for('!'), Some((KEY_1, true)));
        assert_eq!(keyboard.key_for(' '), Some((KEY_SPACE, false)));
        assert_eq!(keyboard.key_for('\n'), Some((KEY_ENTER, false)));
        assert_eq!(keyboard.key_for('é'), None);
    }

    /// The host is told the modifiers only when a key changed them.
    #[test]
    fn the_modifier_keys_change_the_masks() {
        let mut keyboard = UsKeyboard::new().expect("the us keymap");
        let shift = 1 << keyboard.mod_index("Shift");

        let held = keyboard.key(KEY_LEFTSHIFT, true);
        let typed = keyboard.key(KEY_A, true);
        let released = keyboard.key(KEY_LEFTSHIFT, false);

        assert_eq!(
            held,
            Some(ModifierMasks {
                depressed: shift,
                ..ModifierMasks::default()
            })
        );
        assert_eq!(typed, None);
        assert_eq!(released, Some(ModifierMasks::default()));
        let logo = keyboard
            .key(KEY_LEFTMETA, true)
            .expect("Super is a modifier");
        assert_ne!(logo.depressed, 0);
        keyboard.reset();
        assert_eq!(keyboard.modifiers(), ModifierMasks::default());
    }
}

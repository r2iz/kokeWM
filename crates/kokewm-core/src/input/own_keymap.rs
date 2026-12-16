// SPDX-License-Identifier: GPL-3.0-or-later
//! A virtual keyboard's keymap of its own (m3-plan 3 の 41): a typing tool gives each
//! character it types a key of its keymap, whose base level is that character's keysym.
//! The app reads such a key as the seat's key that types the same keysym without
//! modifiers ([`seat_key`]), and types the others under the virtual keyboard's keymap for
//! the moment.

use std::ops::RangeInclusive;

use smithay::input::keyboard::{Keycode, Keysym, xkb};

/// The keycodes an xkb keymap of a Linux keyboard may name: evdev's codes, 8 up.
const KEYCODES: RangeInclusive<u32> = 8..=775;

/// A virtual keyboard's own keymap, compiled.
pub(crate) struct OwnKeymap(xkb::Keymap);

impl OwnKeymap {
    /// The keymap of `text` (xkb's text format), if it compiles.
    pub(crate) fn new(text: &str) -> Option<Self> {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        xkb::Keymap::new_from_string(
            &context,
            text.to_owned(),
            xkb::KEYMAP_FORMAT_TEXT_V1,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .map(Self)
    }

    /// The one keysym key `code` types without modifiers in the keymap's first layout; None
    /// for a key that types none, or more than one.
    pub(crate) fn keysym(&self, code: Keycode) -> Option<Keysym> {
        match self.0.key_get_syms_by_level(code, 0, 0) {
            [keysym] if keysym.raw() != 0 => Some(*keysym),
            _ => None,
        }
    }
}

/// The lowest keycode whose base level types `keysym` alone, of the keys whose base level
/// `base` gives (the seat's keymap in its active layout).
pub(crate) fn seat_key<'a>(
    keysym: Keysym,
    base: impl Fn(Keycode) -> &'a [Keysym],
) -> Option<Keycode> {
    KEYCODES
        .map(Keycode::new)
        .find(|&code| base(code) == [keysym])
}

#[cfg(test)]
mod tests {
    use smithay::input::keyboard::{Keycode, Keysym, keysyms};

    use super::{OwnKeymap, seat_key};

    const KEYMAP: &str = "xkb_keymap {\n\
        xkb_keycodes \"(unnamed)\" { minimum = 8; maximum = 12; <K9> = 9; <K10> = 10; };\n\
        xkb_types \"(unnamed)\" { include \"complete\" };\n\
        xkb_compatibility \"(unnamed)\" { include \"complete\" };\n\
        xkb_symbols \"(unnamed)\" { key <K9> { [ a ] }; key <K10> { [ U3042 ] }; };\n\
        };\n";

    #[test]
    fn a_key_types_its_base_keysym_and_one_without_types_none() {
        let own = OwnKeymap::new(KEYMAP).expect("a keymap");
        assert_eq!(
            own.keysym(Keycode::new(9)),
            Some(Keysym::new(keysyms::KEY_a))
        );
        assert_eq!(own.keysym(Keycode::new(10)), Some(Keysym::new(0x0100_3042)));
        assert_eq!(own.keysym(Keycode::new(11)), None, "no symbols");
        assert_eq!(own.keysym(Keycode::new(300)), None, "past the keymap");
    }

    #[test]
    fn text_that_is_no_keymap_compiles_to_none() {
        assert!(OwnKeymap::new("not a keymap").is_none());
    }

    #[test]
    fn the_seats_key_is_the_lowest_that_types_the_keysym_alone() {
        let a = [Keysym::new(keysyms::KEY_a)];
        let a_or_b = [Keysym::new(keysyms::KEY_a), Keysym::new(keysyms::KEY_b)];
        let base = |code: Keycode| -> &[Keysym] {
            match code.raw() {
                20 => &a_or_b,
                30 | 40 => &a,
                _ => &[],
            }
        };
        assert_eq!(
            seat_key(Keysym::new(keysyms::KEY_a), base),
            Some(Keycode::new(30))
        );
        assert_eq!(seat_key(Keysym::new(keysyms::KEY_b), base), None);
    }
}

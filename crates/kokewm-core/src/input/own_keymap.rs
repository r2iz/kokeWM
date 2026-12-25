// SPDX-License-Identifier: GPL-3.0-or-later
//! A virtual keyboard's keymap of its own (m3-plan 3 の 41): a typing tool gives each
//! character it types a key of its keymap, whose base level is that character's keysym.
//! The app reads such a key as the seat's key that types the same keysym without
//! modifiers ([`seat_key`]), and types the others under the virtual keyboard's keymap for
//! the moment. A remote desktop's keysyms are looked up under the modifiers held
//! ([`SeatKeymap`]; ADR-042).

use std::ops::RangeInclusive;

use smithay::input::keyboard::{Keycode, Keysym, SerializedMods, xkb};

/// The keycodes an xkb keymap of a Linux keyboard may name: evdev's codes, 8 up.
const KEYCODES: RangeInclusive<u32> = 8..=775;

/// A virtual keyboard's own keymap, compiled.
pub(crate) struct OwnKeymap(xkb::Keymap);

impl OwnKeymap {
    /// The keymap of `text` (xkb's text format), if it compiles.
    pub(crate) fn new(text: &str) -> Option<Self> {
        compile(text).map(Self)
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

pub(super) fn compile(text: &str) -> Option<xkb::Keymap> {
    let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    xkb::Keymap::new_from_string(
        &context,
        text.to_owned(),
        xkb::KEYMAP_FORMAT_TEXT_V1,
        xkb::KEYMAP_COMPILE_NO_FLAGS,
    )
}

/// The seat's keymap, to look up which key types a keysym while modifiers are held.
pub(crate) struct SeatKeymap {
    text: String,
    state: xkb::State,
}

impl SeatKeymap {
    /// The keymap of `text` (xkb's text format), if it compiles.
    pub(crate) fn new(text: &str) -> Option<Self> {
        Some(Self {
            text: text.to_owned(),
            state: xkb::State::new(&compile(text)?),
        })
    }

    /// Whether it is the keymap of `text`.
    pub(crate) fn is(&self, text: &str) -> bool {
        self.text == text
    }

    /// The lowest keycode that types `keysym` alone with `modifiers` held, in their layout.
    pub(crate) fn key_typing(
        &mut self,
        keysym: Keysym,
        modifiers: &SerializedMods,
    ) -> Option<Keycode> {
        self.state.update_mask(
            modifiers.depressed,
            modifiers.latched,
            modifiers.locked,
            0,
            0,
            modifiers.layout_effective,
        );
        KEYCODES
            .map(Keycode::new)
            .find(|&code| self.state.key_get_syms(code) == [keysym])
    }

    /// The layouts in which key `code` types `keysym` under some modifiers, a bit each.
    pub(crate) fn layouts_typing(&self, code: Keycode, keysym: Keysym) -> u32 {
        let keymap = self.state.get_keymap();
        let types = |layout: &u32| {
            (0..keymap.num_levels_for_key(code, *layout)).any(|level| {
                let types = keymap.key_get_syms_by_level(code, *layout, level);
                types.contains(&keysym)
            })
        };
        let layouts = (0..keymap.num_layouts_for_key(code)).filter(types);
        layouts.fold(0, |all, layout| all | 1 << layout)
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
    use smithay::input::keyboard::{Keycode, Keysym, SerializedMods, keysyms, xkb};

    use super::{OwnKeymap, SeatKeymap, seat_key};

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

    #[test]
    fn the_key_that_types_a_keysym_follows_the_modifiers() {
        let context = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
        let us = xkb::Keymap::new_from_names(
            &context,
            "",
            "pc105",
            "us,us",
            ",dvorak",
            None,
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )
        .expect("the us layout (xkeyboard-config)");
        let text = us.get_as_string(xkb::KEYMAP_FORMAT_TEXT_V1);
        let mut keymap = SeatKeymap::new(&text).expect("a keymap");
        assert!(keymap.is(&text));
        let shift = SerializedMods {
            depressed: 1 << us.mod_get_index(xkb::MOD_NAME_SHIFT),
            ..SerializedMods::default()
        };
        let none = SerializedMods::default();
        let a = Some(Keycode::new(30 + 8));
        let sym = Keysym::new;

        assert_eq!(keymap.key_typing(sym(keysyms::KEY_a), &none), a);
        assert_eq!(keymap.key_typing(sym(keysyms::KEY_A), &none), None);
        assert_eq!(keymap.key_typing(sym(keysyms::KEY_A), &shift), a);
        assert_eq!(keymap.key_typing(sym(keysyms::KEY_a), &shift), None);
        // Escape has one level: the modifiers do not matter.
        let escape = Some(Keycode::new(1 + 8));
        assert_eq!(keymap.key_typing(sym(keysyms::KEY_Escape), &shift), escape);

        let a = Keycode::new(30 + 8);
        assert_eq!(keymap.layouts_typing(a, sym(keysyms::KEY_a)), 0b11);
        assert_eq!(keymap.layouts_typing(a, sym(keysyms::KEY_A)), 0b11);
        assert_eq!(keymap.layouts_typing(a, sym(keysyms::KEY_Escape)), 0);
        let r = Keycode::new(19 + 8);
        assert_eq!(keymap.layouts_typing(r, sym(keysyms::KEY_R)), 0b01);
        assert_eq!(keymap.layouts_typing(r, sym(keysyms::KEY_P)), 0b10);
    }
}

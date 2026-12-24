// SPDX-License-Identifier: GPL-3.0-or-later
//! The keys of the applications' global shortcuts (ADR-037): which shortcuts a physical key
//! sets off, whether it is taken from the client, and which shortcuts are held down, so that
//! each press is followed by its release whatever changes in between. Whose shortcut each
//! number is, is the app's to know (`app::global_shortcuts`).
//!
//! A shortcut that takes its key (`consume`) is matched as a binding is: exactly its
//! modifiers. One that only watches it is also set off with more modifiers held (push to
//! talk while Shift is held to run), but then yields to any binding of the keys pressed.

use smithay::input::keyboard::Keycode;

use super::KeyInput;
use super::binding::{BindingSpec, Tier};
use super::table;

/// Names a shortcut of an application (the app gives the numbers, never one twice).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ShortcutNumber(pub(crate) u64);

/// A shortcut's keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ShortcutKey {
    pub(crate) number: ShortcutNumber,
    /// The keys; of the flags, `when_inhibited` and `ime_key` count.
    pub(crate) spec: BindingSpec,
    /// The key goes nowhere else. Otherwise it goes on as if there were no shortcut.
    pub(crate) consume: bool,
    /// The user chose the keys: they win over the policy's binding of the same ones.
    pub(crate) configured: bool,
}

/// A shortcut went down, or is held no longer.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Down(ShortcutNumber),
    Up(ShortcutNumber),
}

/// The shortcuts' keys, and those held down.
#[derive(Debug, Default)]
pub(crate) struct ShortcutKeys {
    keys: Vec<ShortcutKey>,
    held: Vec<(Keycode, ShortcutKey)>,
    edges: Vec<Edge>,
}

impl ShortcutKeys {
    /// The shortcuts' keys are `keys` from now on. A shortcut held down that has other keys
    /// now, or none, is held no longer.
    pub(crate) fn set(&mut self, keys: Vec<ShortcutKey>) {
        self.let_go(|_, held| {
            !keys
                .iter()
                .any(|key| key.number == held.number && key.spec.same_keys(&held.spec))
        });
        self.keys = keys;
    }

    /// The physical press `k`, which sets off a binding of the tier `binding` if any
    /// (`inhibited`: a client inhibits the shortcuts). True if a shortcut takes the key: it
    /// goes neither to that binding nor on.
    pub(crate) fn press(
        &mut self,
        k: &KeyInput<'_>,
        inhibited: bool,
        binding: Option<Tier>,
    ) -> bool {
        // A press whose release never came gives its shortcuts up.
        self.release(k.code);
        let mut taken = false;
        for key in &self.keys {
            if inhibited && !key.spec.flags.when_inhibited {
                continue;
            }
            let wins = match binding {
                None => true,
                Some(Tier::Policy) => key.configured,
                Some(Tier::Emergency | Tier::Config) => false,
            };
            let exact = wins && table::matches(&key.spec, k);
            let watched =
                !key.consume && binding.is_none() && table::matches_among_more(&key.spec, k);
            if exact || watched {
                taken |= key.consume;
                // Two keys of one keysym (Control_L on Caps Lock too) hold it together.
                if !is_held(&self.held, key.number) {
                    self.edges.push(Edge::Down(key.number));
                }
                self.held.push((k.code, key.clone()));
            }
        }
        taken
    }

    /// The physical key `code` went up: the shortcuts it set off are held no longer.
    pub(crate) fn release(&mut self, code: Keycode) {
        self.let_go(|held, _| held == code);
    }

    /// No shortcut is held any longer (the screen locks, the VT leaves).
    pub(crate) fn release_all(&mut self) {
        self.let_go(|_, _| true);
    }

    /// The presses `gone` picks hold their shortcuts no longer: each that no other key holds
    /// went up.
    fn let_go(&mut self, gone: impl Fn(Keycode, &ShortcutKey) -> bool) {
        let mut went = Vec::new();
        for (_, key) in (self.held).extract_if(.., |(code, key)| gone(*code, key)) {
            if !went.contains(&key.number) {
                went.push(key.number);
            }
        }
        went.retain(|number| !is_held(&self.held, *number));
        self.edges.extend(went.into_iter().map(Edge::Up));
    }

    /// What happened since the last call, in order.
    pub(crate) fn take_edges(&mut self) -> Vec<Edge> {
        std::mem::take(&mut self.edges)
    }
}

fn is_held(held: &[(Keycode, ShortcutKey)], number: ShortcutNumber) -> bool {
    held.iter().any(|(_, key)| key.number == number)
}

#[cfg(test)]
mod tests {
    use koke_time::MonoTime;
    use smithay::input::keyboard::{Keysym, keysyms};

    use super::*;
    use crate::input::binding::{BindingFlags, ModKey, Mods};

    const NONE: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
        logo: false,
    };
    const SHIFT: Mods = Mods {
        shift: true,
        ..NONE
    };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const F9: (u32, u32) = (75, keysyms::KEY_F9);
    const RIGHT_CTRL: (u32, u32) = (105, keysyms::KEY_Control_R);
    const MUHENKAN: (u32, u32) = (102, keysyms::KEY_Muhenkan);

    fn takes(number: u64, keys: &str) -> ShortcutKey {
        ShortcutKey {
            number: ShortcutNumber(number),
            spec: BindingSpec::parse(keys, ModKey::Super).expect("keys"),
            consume: true,
            configured: true,
        }
    }

    fn watches(number: u64, keys: &str) -> ShortcutKey {
        let spec = BindingSpec::parse_watched(keys, ModKey::Super).expect("keys");
        ShortcutKey {
            spec: BindingSpec {
                flags: BindingFlags {
                    ime_key: true,
                    ..spec.flags
                },
                ..spec
            },
            consume: false,
            ..takes(number, "F1")
        }
    }

    fn keys(set: &[ShortcutKey]) -> ShortcutKeys {
        let mut keys = ShortcutKeys::default();
        keys.set(set.to_vec());
        keys
    }

    fn press_as(
        keys: &mut ShortcutKeys,
        (code, sym): (u32, u32),
        mods: Mods,
        inhibited: bool,
        binding: Option<Tier>,
    ) -> (bool, Vec<Edge>) {
        let syms = [Keysym::new(sym)];
        let k = KeyInput {
            code: Keycode::new(code),
            pressed: true,
            mods,
            syms: &syms,
            raw_syms: &syms,
            time: MonoTime::ORIGIN,
        };
        (keys.press(&k, inhibited, binding), keys.take_edges())
    }

    fn press(keys: &mut ShortcutKeys, key: (u32, u32), mods: Mods) -> (bool, Vec<Edge>) {
        press_as(keys, key, mods, false, None)
    }

    fn release(keys: &mut ShortcutKeys, (code, _): (u32, u32)) -> Vec<Edge> {
        keys.release(Keycode::new(code));
        keys.take_edges()
    }

    fn down(number: u64) -> Edge {
        Edge::Down(ShortcutNumber(number))
    }

    fn up(number: u64) -> Edge {
        Edge::Up(ShortcutNumber(number))
    }

    #[test]
    fn a_press_and_its_release_are_told_and_the_key_is_taken() {
        let mut keys = keys(&[takes(1, "F9")]);
        assert_eq!(press(&mut keys, F9, NONE), (true, vec![down(1)]));
        assert_eq!(release(&mut keys, F9), [up(1)]);
        assert_eq!(release(&mut keys, F9), [], "once");
    }

    #[test]
    fn a_shortcut_that_takes_its_key_needs_its_modifiers_exactly() {
        let mut keys = keys(&[takes(1, "F9"), takes(2, "Ctrl+F9")]);
        assert_eq!(press(&mut keys, F9, CTRL), (true, vec![down(2)]));
        assert!(!press(&mut keys, F9, SHIFT).0);
    }

    #[test]
    fn a_watched_key_goes_on_and_may_have_more_modifiers() {
        let mut keys = keys(&[watches(1, "F9"), watches(2, "Ctrl+F9")]);
        assert_eq!(press(&mut keys, F9, SHIFT), (false, vec![down(1)]));
        assert_eq!(release(&mut keys, F9), [up(1)]);
        assert_eq!(press(&mut keys, F9, CTRL), (false, vec![down(1), down(2)]));
    }

    /// The modifier's own press comes with the modifier held.
    #[test]
    fn a_modifier_or_a_key_of_the_input_method_may_be_watched() {
        let mut keys = keys(&[watches(1, "Control_R"), watches(2, "Muhenkan")]);
        assert_eq!(press(&mut keys, RIGHT_CTRL, CTRL), (false, vec![down(1)]));
        assert_eq!(press(&mut keys, MUHENKAN, NONE), (false, vec![down(2)]));
    }

    #[test]
    fn the_bindings_keep_their_keys_but_for_the_policys_the_user_gave_away() {
        let auto = ShortcutKey {
            configured: false,
            ..takes(2, "F9")
        };
        let mut keys = keys(&[takes(1, "F9"), auto, watches(3, "F9")]);
        let mut with = |mods, binding| press_as(&mut keys, F9, mods, false, binding);
        assert_eq!(with(NONE, Some(Tier::Config)), (false, vec![]));
        assert_eq!(
            with(NONE, Some(Tier::Policy)),
            (true, vec![down(1), down(3)])
        );
        assert_eq!(
            with(SHIFT, Some(Tier::Policy)),
            (false, vec![up(1), up(3)]),
            "Shift+F9 is the policy's; the press before gives up"
        );
    }

    #[test]
    fn a_client_that_inhibits_the_shortcuts_keeps_the_keys_but_of_those_flagged() {
        let mut flagged = watches(2, "F9");
        flagged.spec.flags.when_inhibited = true;
        let mut keys = keys(&[takes(1, "F9"), flagged]);
        assert_eq!(
            press_as(&mut keys, F9, NONE, true, None),
            (false, vec![down(2)])
        );
    }

    #[test]
    fn a_key_sets_every_shortcut_of_it_off() {
        let mut keys = keys(&[takes(1, "F9"), watches(2, "F9")]);
        assert_eq!(press(&mut keys, F9, NONE), (true, vec![down(1), down(2)]));
        assert_eq!(release(&mut keys, F9), [up(1), up(2)]);
    }

    #[test]
    fn a_held_shortcut_whose_keys_change_is_let_go_and_one_that_keeps_them_is_not() {
        let mut keys = keys(&[takes(1, "F9"), takes(2, "F9"), takes(3, "F9")]);
        press(&mut keys, F9, NONE);
        let flags_changed = ShortcutKey {
            consume: false,
            ..takes(1, "F9")
        };
        keys.set(vec![flags_changed, takes(2, "F10")]);
        assert_eq!(keys.take_edges(), [up(2), up(3)]);
        assert_eq!(release(&mut keys, F9), [up(1)]);
    }

    /// `ctrl:nocaps`: Caps Lock is a Control_L too. The shortcut goes down with the first of
    /// its keys and up with the last.
    #[test]
    fn two_keys_of_one_keysym_hold_a_shortcut_together() {
        let caps = (66, keysyms::KEY_Control_L);
        let ctrl = (37, keysyms::KEY_Control_L);
        let mut keys = keys(&[watches(1, "Control_L")]);
        assert_eq!(press(&mut keys, caps, NONE), (false, vec![down(1)]));
        assert_eq!(press(&mut keys, ctrl, CTRL), (false, vec![]));
        assert_eq!(release(&mut keys, caps), []);
        assert_eq!(release(&mut keys, ctrl), [up(1)]);

        press(&mut keys, caps, NONE);
        press(&mut keys, ctrl, CTRL);
        keys.release_all();
        assert_eq!(keys.take_edges(), [up(1)]);
        press(&mut keys, caps, NONE);
        press(&mut keys, ctrl, CTRL);
        keys.take_edges();
        keys.set(Vec::new());
        assert_eq!(keys.take_edges(), [up(1)]);
    }

    #[test]
    fn everything_held_is_let_go_at_once() {
        let mut keys = keys(&[watches(1, "F9"), watches(2, "Control_R")]);
        press(&mut keys, RIGHT_CTRL, CTRL);
        press(&mut keys, F9, CTRL);
        keys.release_all();
        assert_eq!(keys.take_edges(), [up(2), up(1)]);
        assert_eq!(release(&mut keys, F9), []);
    }
}

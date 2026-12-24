// SPDX-License-Identifier: GPL-3.0-or-later
//! The table of the configured and the policy's bindings, and how a key is matched against
//! it (m2-plan 3.5): tier by tier, the strongest first; within a tier, by the key's keysyms
//! with the modifiers applied, then by those of its first shift level, then by its keycode.
//! Keys are bound once. The keys of the emergency combinations and of the input method
//! are refused unless the binding is flagged for the latter.

use smithay::input::keyboard::{Keycode, Keysym, keysyms};

use super::KeyInput;
use super::binding::{Action, BindingError, BindingFlags, BindingSpec, ModKey, Tier, Trigger};
use super::emergency;

/// A binding the table refuses.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum BindingRefused {
    #[error("the keys are bound already (in the {0:?} tier)")]
    Held(Tier),
    #[error("the key is the input method's; a binding takes it only if flagged so")]
    ImeKey,
}

/// A binding, as text, that cannot be bound.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum DeclareError {
    #[error(transparent)]
    Unreadable(#[from] BindingError),
    #[error(transparent)]
    Refused(#[from] BindingRefused),
}

/// One binding of the table: its keys, what it does and its tier.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Binding {
    pub(crate) tier: Tier,
    pub(crate) spec: BindingSpec,
    pub(crate) action: Action,
}

/// The configured and the policy's bindings, with the Mod key they are written with. A
/// binding of the same modifiers and trigger as one of the same or a stronger tier is
/// refused, whatever the flags, and one of a weaker tier is pushed out.
#[derive(Clone, Debug)]
pub(crate) struct BindingTable {
    mod_key: ModKey,
    /// In the order of their tiers.
    entries: Vec<Binding>,
}

impl BindingTable {
    /// A table without bindings, whose `Mod` is `mod_key`.
    pub(crate) fn new(mod_key: ModKey) -> Self {
        Self {
            mod_key,
            entries: Vec::new(),
        }
    }

    /// The key `Mod` stands for, in the bindings and the emergency combinations.
    pub(crate) fn mod_key(&self) -> ModKey {
        self.mod_key
    }

    /// Reads `text` (see [`BindingSpec::parse`]) and binds it with `flags` to `action` in
    /// `tier` (see [`BindingTable::insert`]).
    pub(crate) fn declare(
        &mut self,
        tier: Tier,
        text: &str,
        flags: BindingFlags,
        action: Action,
    ) -> Result<Option<Binding>, DeclareError> {
        let spec = BindingSpec {
            flags,
            ..BindingSpec::parse(text, self.mod_key)?
        };
        Ok(self.insert(tier, spec, action)?)
    }

    /// Binds `spec` to `action` in `tier`. Returns the binding of a weaker tier that held
    /// the keys, now pushed out.
    pub(crate) fn insert(
        &mut self,
        tier: Tier,
        spec: BindingSpec,
        action: Action,
    ) -> Result<Option<Binding>, BindingRefused> {
        if self.holder(&spec) == Some(Tier::Emergency) {
            return Err(BindingRefused::Held(Tier::Emergency));
        }
        if let Trigger::Key(sym) = spec.trigger
            && is_ime_key(sym)
            && !spec.flags.ime_key
        {
            return Err(BindingRefused::ImeKey);
        }
        let held = self.entries.iter().position(|b| b.spec.same_keys(&spec));
        let pushed_out = match held {
            Some(at) if self.entries[at].tier <= tier => {
                return Err(BindingRefused::Held(self.entries[at].tier));
            }
            Some(at) => Some(self.entries.remove(at)),
            None => None,
        };
        let at = self.entries.partition_point(|b| b.tier <= tier);
        self.entries.insert(at, Binding { tier, spec, action });
        Ok(pushed_out)
    }

    /// The tier that holds the keys of `spec`, if any does: the emergency combinations or a
    /// binding of them, written the same way.
    pub(crate) fn holder(&self, spec: &BindingSpec) -> Option<Tier> {
        if emergency::reserved(self.mod_key).any(|keys| keys.same_keys(spec)) {
            return Some(Tier::Emergency);
        }
        let held = self.entries.iter().find(|b| b.spec.same_keys(spec));
        held.map(|b| b.tier)
    }

    /// The binding that `k` sets off, among those `allowed`: the strongest tier with a
    /// match wins; within it, the earliest level (see the module documentation). A key
    /// with a keysym of the input method sets off only a binding flagged for it.
    pub(crate) fn find(
        &self,
        k: &KeyInput<'_>,
        allowed: impl Fn(&BindingFlags) -> bool,
    ) -> Option<&Binding> {
        let ime = is_ime_input(k);
        let levels = levels(k);
        self.entries
            .chunk_by(|a, b| a.tier == b.tier)
            .find_map(|tier| {
                levels.iter().find_map(|level| {
                    tier.iter()
                        .find(|b| allowed(&b.spec.flags) && sets_off(&b.spec, k, ime, level))
                })
            })
    }
}

/// Whether `k` sets off a binding of `spec` at any level [`BindingTable::find`] tries,
/// tiers and flags aside (but the input method's keys): an overview mode's own key, which
/// closes it (`app::overview`).
pub(crate) fn matches(spec: &BindingSpec, k: &KeyInput<'_>) -> bool {
    let ime = is_ime_input(k);
    levels(k).iter().any(|level| sets_off(spec, k, ime, level))
}

/// [`matches`], whatever modifiers are held besides those of `spec`.
pub(crate) fn matches_among_more(spec: &BindingSpec, k: &KeyInput<'_>) -> bool {
    let held = BindingSpec {
        mods: k.mods,
        ..*spec
    };
    spec.mods.within(k.mods) && matches(&held, k)
}

/// The levels `k` is matched at, in order.
fn levels<'a>(k: &KeyInput<'a>) -> [Level<'a>; 3] {
    [
        Level::Syms(k.syms),
        Level::Syms(k.raw_syms),
        Level::Code(k.code),
    ]
}

/// Whether `k` (a key of the input method if `ime`) sets off `spec` at `level`.
fn sets_off(spec: &BindingSpec, k: &KeyInput<'_>, ime: bool, level: &Level<'_>) -> bool {
    (!ime || spec.flags.ime_key) && spec.mods == k.mods && level.has(spec.trigger)
}

/// Whether `k` has a keysym of the input method.
fn is_ime_input(k: &KeyInput<'_>) -> bool {
    k.syms.iter().chain(k.raw_syms).any(|sym| is_ime_key(*sym))
}

/// One way a key is matched.
enum Level<'a> {
    Syms(&'a [Keysym]),
    Code(Keycode),
}

impl Level<'_> {
    fn has(&self, trigger: Trigger) -> bool {
        match (self, trigger) {
            (Level::Syms(syms), Trigger::Key(sym)) => syms.contains(&sym),
            (Level::Code(code), Trigger::Code(bound)) => *code == bound,
            _ => false,
        }
    }
}

/// Whether `sym` is a key of the input method: the Japanese (Kanji…Eisu_toggle) and the
/// Korean (Hangul…Hangul_Special) input keys.
pub(crate) fn is_ime_key(sym: Keysym) -> bool {
    (keysyms::KEY_Kanji..=keysyms::KEY_Hangul_Special).contains(&sym.raw())
}

#[cfg(test)]
mod tests {
    use koke_time::MonoTime;
    use smithay::input::keyboard::{Keycode, Keysym, keysyms};

    use super::{Binding, BindingRefused, BindingTable, DeclareError, is_ime_key, matches};
    use crate::input::KeyInput;
    use crate::input::binding::{
        Action, BindingError, BindingFlags, BindingSpec, ModKey, Mods, PolicyBindingId, Tier,
    };

    const SUPER: Mods = Mods {
        ctrl: false,
        alt: false,
        shift: false,
        logo: true,
    };
    const SUPER_SHIFT: Mods = Mods {
        shift: true,
        ..SUPER
    };
    const CTRL_ALT: Mods = Mods {
        ctrl: true,
        alt: true,
        shift: false,
        logo: false,
    };

    fn spec(s: &str) -> BindingSpec {
        BindingSpec::parse(s, ModKey::Super).expect("a binding")
    }

    fn syms(raw: u32) -> [Keysym; 1] {
        [Keysym::new(raw)]
    }

    fn pressed<'a>(code: u32, mods: Mods, syms: &'a [Keysym], raw: &'a [Keysym]) -> KeyInput<'a> {
        KeyInput {
            code: Keycode::new(code),
            pressed: true,
            mods,
            syms,
            raw_syms: raw,
            time: MonoTime::ORIGIN,
        }
    }

    fn found<'t>(table: &'t BindingTable, k: &KeyInput<'_>) -> Option<&'t Action> {
        table.find(k, |_| true).map(|b| &b.action)
    }

    #[test]
    fn keys_are_bound_once_per_tier_and_a_stronger_tier_pushes_a_weaker_out() {
        let policy_q = Action::Policy(PolicyBindingId(1));
        let mut table = BindingTable::new(ModKey::Super);
        assert_eq!(
            table.insert(Tier::Policy, spec("Mod+Q"), policy_q.clone()),
            Ok(None)
        );

        assert_eq!(
            table.insert(Tier::Config, spec("Mod+Q"), Action::Lock),
            Ok(Some(Binding {
                tier: Tier::Policy,
                spec: spec("Mod+Q"),
                action: policy_q.clone()
            })),
            "the configuration's binding wins and the policy's is handed back"
        );
        assert_eq!(
            table.insert(Tier::Policy, spec("Mod+Q"), policy_q),
            Err(BindingRefused::Held(Tier::Config)),
            "a weaker tier is refused"
        );
        let mut repeating = spec("Mod+Q");
        repeating.flags.repeat = true;
        assert_eq!(
            table.insert(Tier::Config, repeating, Action::Exit),
            Err(BindingRefused::Held(Tier::Config)),
            "the same tier is refused, whatever the flags"
        );

        let q = syms(keysyms::KEY_q);
        let k = pressed(24, SUPER, &q, &q);
        assert_eq!(found(&table, &k), Some(&Action::Lock));
        assert_eq!(table.find(&k, |f| f.when_locked), None);
    }

    /// Super+Shift+2 on a jp layout: `quotedbl` with the modifiers applied, `2` on the
    /// first shift level.
    #[test]
    fn a_stronger_tier_wins_on_any_level_and_a_tier_takes_its_first_level() {
        let shifted = syms(keysyms::KEY_quotedbl);
        let raw = syms(keysyms::KEY_2);
        let k = pressed(11, SUPER_SHIFT, &shifted, &raw);

        let mut table = BindingTable::new(ModKey::Super);
        table
            .insert(Tier::Config, spec("Mod+Shift+2"), Action::ReloadConfig)
            .expect("free keys");
        table
            .insert(
                Tier::Policy,
                spec("Mod+Shift+quotedbl"),
                Action::Policy(PolicyBindingId(1)),
            )
            .expect("free keys");
        assert_eq!(
            found(&table, &k),
            Some(&Action::ReloadConfig),
            "the configuration's binding is not shadowed by the policy's"
        );

        table
            .insert(Tier::Config, spec("Mod+Shift+quotedbl"), Action::Lock)
            .expect("a weaker tier's keys");
        assert_eq!(
            found(&table, &k),
            Some(&Action::Lock),
            "within a tier, the keysyms with the modifiers applied come first"
        );
    }

    #[test]
    fn within_a_tier_the_keycode_comes_after_the_keysyms() {
        let shifted = syms(keysyms::KEY_quotedbl);
        let raw = syms(keysyms::KEY_2);
        let k = pressed(11, SUPER_SHIFT, &shifted, &raw);
        let mut table = BindingTable::new(ModKey::Super);
        table
            .insert(Tier::Config, spec("Mod+Shift+code:11"), Action::Exit)
            .expect("free keys");
        assert_eq!(found(&table, &k), Some(&Action::Exit), "by keycode");

        table
            .insert(Tier::Config, spec("Mod+Shift+2"), Action::ReloadConfig)
            .expect("free keys");
        assert_eq!(
            found(&table, &k),
            Some(&Action::ReloadConfig),
            "the first shift level before the keycode"
        );
        assert_eq!(
            found(&table, &pressed(11, SUPER, &raw, &raw)),
            None,
            "a keycode needs its exact modifiers too"
        );

        let mut policy = BindingTable::new(ModKey::Super);
        policy
            .insert(Tier::Config, spec("Mod+Shift+code:11"), Action::Exit)
            .expect("free keys");
        policy
            .insert(
                Tier::Policy,
                spec("Mod+Shift+quotedbl"),
                Action::Policy(PolicyBindingId(1)),
            )
            .expect("free keys");
        assert_eq!(
            found(&policy, &k),
            Some(&Action::Exit),
            "a stronger tier's keycode before a weaker tier's keysyms"
        );
    }

    #[test]
    fn the_emergency_combinations_keys_are_refused_by_keysym_and_by_keycode() {
        let mut table = BindingTable::new(ModKey::Super);
        for keys in [
            "Ctrl+Alt+F1",
            "Ctrl+Alt+F12",
            "Ctrl+Alt+code:67",
            "Mod+Ctrl+Shift+Escape",
            "Mod+Ctrl+Shift+P",
            "Mod+Ctrl+Shift+code:33",
        ] {
            assert_eq!(
                table.insert(Tier::Config, spec(keys), Action::Exit),
                Err(BindingRefused::Held(Tier::Emergency)),
                "{keys}"
            );
        }
        let f1 = syms(keysyms::KEY_F1);
        assert_eq!(found(&table, &pressed(67, CTRL_ALT, &f1, &f1)), None);

        let mut alt = BindingTable::new(ModKey::Alt);
        assert_eq!(
            alt.insert(Tier::Config, spec("Mod+Ctrl+Shift+P"), Action::Exit),
            Ok(None),
            "Super+Ctrl+Shift+P is free when Mod is Alt"
        );
        assert_eq!(
            alt.declare(
                Tier::Config,
                "Mod+Ctrl+Shift+P",
                BindingFlags::default(),
                Action::Exit
            ),
            Err(DeclareError::Refused(BindingRefused::Held(Tier::Emergency)))
        );
    }

    #[test]
    fn an_input_method_key_is_bound_only_by_a_flagged_binding() {
        let mut table = BindingTable::new(ModKey::Super);
        assert_eq!(
            table.insert(Tier::Config, spec("Zenkaku_Hankaku"), Action::Exit),
            Err(BindingRefused::ImeKey)
        );
        assert_eq!(
            table.insert(Tier::Config, spec("Mod+Henkan"), Action::Exit),
            Err(BindingRefused::ImeKey)
        );
        let mut flagged = spec("Zenkaku_Hankaku");
        flagged.flags.ime_key = true;
        assert_eq!(table.insert(Tier::Config, flagged, Action::Lock), Ok(None));
        let zenkaku = syms(keysyms::KEY_Zenkaku_Hankaku);
        assert_eq!(
            found(&table, &pressed(49, Mods::default(), &zenkaku, &zenkaku)),
            Some(&Action::Lock)
        );

        // A key bound by its keycode is the input method's if the layout makes it so.
        table
            .insert(Tier::Config, spec("Mod+code:49"), Action::Exit)
            .expect("free keys");
        assert_eq!(
            found(&table, &pressed(49, SUPER, &zenkaku, &zenkaku)),
            None,
            "the jp layout's Zenkaku_Hankaku key"
        );
        let grave = syms(keysyms::KEY_grave);
        assert_eq!(
            found(&table, &pressed(49, SUPER, &grave, &grave)),
            Some(&Action::Exit),
            "the us layout's grave key"
        );
        let kanji = syms(keysyms::KEY_Kanji);
        assert_eq!(
            found(&table, &pressed(49, SUPER, &kanji, &zenkaku)),
            None,
            "any level of the input method's makes the key the input method's"
        );
    }

    #[test]
    fn the_input_method_keys_are_the_japanese_and_korean_input_keysyms() {
        for raw in [
            keysyms::KEY_Kanji,
            keysyms::KEY_Muhenkan,
            keysyms::KEY_Henkan_Mode,
            keysyms::KEY_Hiragana_Katakana,
            keysyms::KEY_Zenkaku_Hankaku,
            keysyms::KEY_Eisu_toggle,
            keysyms::KEY_Hangul,
            keysyms::KEY_Hangul_Hanja,
        ] {
            assert!(is_ime_key(Keysym::new(raw)), "{raw:#x}");
        }
        for raw in [
            keysyms::KEY_Multi_key,
            keysyms::KEY_grave,
            keysyms::KEY_space,
            keysyms::KEY_Mode_switch,
        ] {
            assert!(!is_ime_key(Keysym::new(raw)), "{raw:#x}");
        }
    }

    #[test]
    fn a_declaration_is_read_with_the_tables_mod_key_and_its_flags() {
        let mut table = BindingTable::new(ModKey::Alt);
        let flags = BindingFlags {
            repeat: true,
            ..BindingFlags::default()
        };
        assert_eq!(
            table.declare(Tier::Config, "Mod+Return", flags, Action::Exit),
            Ok(None)
        );
        let ret = syms(keysyms::KEY_Return);
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        let bound = table
            .find(&pressed(36, alt, &ret, &ret), |_| true)
            .expect("Alt+Return");
        assert_eq!(bound.spec.flags, flags);
        assert_eq!(
            table.declare(Tier::Config, "Mod+", flags, Action::Exit),
            Err(DeclareError::Unreadable(BindingError::EmptyPart))
        );
    }

    /// A binding's own keys, at any level, with exactly its modifiers: what closes the
    /// overview mode it opened.
    #[test]
    fn a_spec_matches_its_own_keys() {
        let e = syms(keysyms::KEY_e);
        let upper = syms(keysyms::KEY_E);
        let by_sym = spec("Mod+E");
        assert!(matches(&by_sym, &pressed(26 + 8, SUPER, &e, &e)));
        assert!(
            matches(&by_sym, &pressed(26 + 8, SUPER, &upper, &e)),
            "the first level"
        );
        assert!(!matches(&by_sym, &pressed(26 + 8, SUPER_SHIFT, &e, &e)));
        assert!(!matches(&by_sym, &pressed(26 + 8, CTRL_ALT, &e, &e)));
        let by_code = spec("Mod+code:34");
        assert!(matches(&by_code, &pressed(34, SUPER, &e, &e)));
        assert!(!matches(&by_code, &pressed(35, SUPER, &e, &e)));
        let kanji = syms(keysyms::KEY_Kanji);
        let ime_code = spec("Mod+code:100");
        assert!(!matches(&ime_code, &pressed(100, SUPER, &kanji, &kanji)));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! How a key binding is written (`Mod+Shift+Return`, `Mod+code:49`) and what it does
//! (m2-plan 3.5). The table of bindings is `table`; the fixed emergency combinations are
//! `emergency`.

use std::fmt;

use smithay::input::keyboard::{Keycode, Keysym, xkb};

/// The key that `Mod` stands for (m2-plan 3.6).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum ModKey {
    Super,
    Alt,
}

/// The modifiers a binding needs held, exactly.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Mods {
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
    pub(crate) shift: bool,
    /// Super.
    pub(crate) logo: bool,
}

impl Mods {
    /// The modifiers that keys whose first-level keysyms are `syms` hold while they are
    /// down.
    pub(crate) fn held_by(syms: impl IntoIterator<Item = Keysym>) -> Self {
        syms.into_iter()
            .fold(Self::default(), |mods, sym| match sym {
                Keysym::Control_L | Keysym::Control_R => Self { ctrl: true, ..mods },
                Keysym::Alt_L | Keysym::Alt_R | Keysym::Meta_L | Keysym::Meta_R => {
                    Self { alt: true, ..mods }
                }
                Keysym::Shift_L | Keysym::Shift_R => Self {
                    shift: true,
                    ..mods
                },
                Keysym::Super_L | Keysym::Super_R => Self { logo: true, ..mods },
                _ => mods,
            })
    }

    /// Whether all of these are held where `held` are.
    pub(crate) fn within(self, held: Self) -> bool {
        (!self.ctrl || held.ctrl)
            && (!self.alt || held.alt)
            && (!self.shift || held.shift)
            && (!self.logo || held.logo)
    }
}

/// What sets a binding off.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Trigger {
    /// A key, by its keysym: matched against the key's keysyms with the held modifiers
    /// applied, then against its keysyms of the first shift level.
    Key(Keysym),
    /// A key, by its xkb keycode (evdev + 8), whatever the layout gives it: matched after
    /// the keysyms.
    Code(Keycode),
}

/// When a binding applies besides the usual case.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct BindingFlags {
    /// Repeats while its key is held, at the keyboard's repeat delay and rate.
    pub(crate) repeat: bool,
    /// Applies while the screen is locked.
    pub(crate) when_locked: bool,
    /// Applies while a client inhibits the shortcuts.
    pub(crate) when_inhibited: bool,
    /// May take a key of the input method (Zenkaku_Hankaku, Henkan, Hangul…), which is
    /// otherwise never bound.
    pub(crate) ime_key: bool,
}

/// One binding's keys and flags, as the configuration and the policy write them.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct BindingSpec {
    pub(crate) trigger: Trigger,
    pub(crate) mods: Mods,
    pub(crate) flags: BindingFlags,
}

/// A binding that cannot be read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum BindingError {
    #[error("a binding has an empty part")]
    EmptyPart,
    #[error("unknown modifier {0:?}")]
    UnknownModifier(String),
    #[error("modifier {0:?} given twice")]
    RepeatedModifier(String),
    #[error("unknown key {0:?}")]
    UnknownKey(String),
    #[error("{0:?} is not an xkb keycode (code:N with N at least 8)")]
    BadKeycode(String),
    #[error("a binding needs a key besides its modifiers")]
    ModifiersOnly,
}

/// The prefix of a key written by its keycode.
const CODE_PREFIX: &str = "code:";

impl BindingSpec {
    /// Reads `Mod+Shift+Return`: modifiers (`Mod` is `m`; `Super`, `Alt`, `Ctrl`, `Shift`,
    /// in any case), then one key: by its xkb keysym name, or by its xkb keycode as
    /// `code:N`. A single letter means its key (`Mod+Q` is the Q key, not Shift+Q). A key
    /// that changes the modifier or lock state (`Super_L`, `ISO_Level3_Shift`, `Caps_Lock`)
    /// is not a key of its own: bindings of modifiers alone are not made (m2-plan 3.5). The
    /// flags are the defaults.
    pub(crate) fn parse(s: &str, m: ModKey) -> Result<Self, BindingError> {
        let spec = Self::parse_watched(s, m)?;
        match spec.trigger {
            Trigger::Key(sym) if sym.is_modifier_key() => Err(BindingError::ModifiersOnly),
            _ => Ok(spec),
        }
    }

    /// Reads keys that are only watched, not taken (a global shortcut's, ADR-037): as
    /// [`Self::parse`] does, but the key may be one that changes the modifier or lock state,
    /// by its keysym (`Control_R`).
    pub(crate) fn parse_watched(s: &str, m: ModKey) -> Result<Self, BindingError> {
        let mut parts: Vec<&str> = s.split('+').collect();
        if parts.iter().any(|part| part.is_empty()) {
            return Err(BindingError::EmptyPart);
        }
        let name = parts.pop().expect("split yields at least one part");
        let mut mods = Mods::default();
        for part in parts {
            let held = match modifier_named(part, m) {
                Some(Modifier::Ctrl) => &mut mods.ctrl,
                Some(Modifier::Alt) => &mut mods.alt,
                Some(Modifier::Shift) => &mut mods.shift,
                Some(Modifier::Logo) => &mut mods.logo,
                None => return Err(BindingError::UnknownModifier(part.into())),
            };
            if std::mem::replace(held, true) {
                return Err(BindingError::RepeatedModifier(part.into()));
            }
        }
        if modifier_named(name, m).is_some() {
            return Err(BindingError::ModifiersOnly);
        }
        Ok(Self {
            trigger: trigger_named(name)?,
            mods,
            flags: BindingFlags::default(),
        })
    }

    /// Whether `other` is set off by the same keys.
    pub(crate) fn same_keys(&self, other: &Self) -> bool {
        self.trigger == other.trigger && self.mods == other.mods
    }
}

/// The keys as they are written, with `Super` or `Alt` for `Mod`; not the flags.
impl fmt::Display for BindingSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Mods {
            ctrl,
            alt,
            shift,
            logo,
        } = self.mods;
        for (held, name) in [
            (logo, "Super"),
            (ctrl, "Ctrl"),
            (alt, "Alt"),
            (shift, "Shift"),
        ] {
            if held {
                write!(f, "{name}+")?;
            }
        }
        match self.trigger {
            Trigger::Key(sym) => f.write_str(&xkb::keysym_get_name(sym)),
            Trigger::Code(code) => write!(f, "{CODE_PREFIX}{}", code.raw()),
        }
    }
}

/// Which bindings win (in this order).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Tier {
    /// The fixed combinations of the key router.
    Emergency,
    /// The configuration's.
    Config,
    /// The policy's.
    Policy,
}

/// What a fixed emergency combination does.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum EmergencyAction {
    SwitchVt(u32),
    ToggleShortcutsInhibit,
    /// Hands the policy to the built-in floating policy, or back.
    TogglePolicyFallback,
    BypassIme,
    RestartIme,
}

/// A binding the policy declared, by the index the app gave it.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PolicyBindingId(pub(crate) u32);

/// What a binding does. The loop carries it out, after the key's dispatch.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "M2 stage 1 A8: the configuration binds the other actions"
    )
)]
pub(crate) enum Action {
    Emergency(EmergencyAction),
    Spawn(Vec<String>),
    /// Starts `[bell] command`, which no binding does (`app::bell`).
    BellCommand(Vec<String>),
    Exit,
    Lock,
    ReloadConfig,
    Policy(PolicyBindingId),
    /// Wayfire's fast-switcher (m4-plan E14): the next window while the modifier is held, or
    /// the one before (`backward`).
    FastSwitcher {
        backward: bool,
    },
    /// Wayfire's expo (m4-plan E9): the output's groups side by side.
    Expo,
    /// Wayfire's switcher (m4-plan E13): the windows on a row while the modifier is held,
    /// from the next one, or the one before (`backward`).
    Switcher {
        backward: bool,
    },
    /// Wayfire's wrot reset (m4-plan E16): every window straight again (`all`), or the
    /// focused one.
    Straighten {
        all: bool,
    },
    /// Wayfire's annotate clear (m4-plan E19): the output under the pointer shows no line.
    ClearAnnotations,
    /// Wayfire's fisheye toggle (m4-plan E17): the lens goes on the output under the
    /// pointer, or comes off.
    ToggleFisheye,
    /// What the switchable shares show (`app::screencast::switchable`; ADR-051).
    Share(Shared),
    /// Over to the first virtual output, or back to the monitors (`app::virtual_outputs`;
    /// ADR-051).
    Cross(Crossing),
}

impl Action {
    /// Whether it may show more to those the screen is shared with: such an action is done by
    /// the user's own keys alone (ADR-051).
    pub(crate) fn widens_a_share(&self) -> bool {
        matches!(
            self,
            Self::Share(Shared::FocusedWindow | Shared::FocusedOutput) | Self::Cross(_)
        )
    }
}

/// What a binding takes over to a virtual output, or back from one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Crossing {
    /// The window with the focus.
    Window,
    /// The pointer.
    Pointer,
}

/// What a binding turns the switchable shares to.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Shared {
    /// The window with the focus.
    FocusedWindow,
    /// Its output.
    FocusedOutput,
    /// Black.
    Nothing,
}

/// A modifier a binding may hold.
#[derive(Copy, Clone)]
enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Logo,
}

/// The modifier named `name` (any case), with `Mod` standing for `m`.
fn modifier_named(name: &str, m: ModKey) -> Option<Modifier> {
    let is = |s: &str| name.eq_ignore_ascii_case(s);
    if is("Mod") {
        Some(match m {
            ModKey::Super => Modifier::Logo,
            ModKey::Alt => Modifier::Alt,
        })
    } else if is("Super") || is("Logo") {
        Some(Modifier::Logo)
    } else if is("Alt") {
        Some(Modifier::Alt)
    } else if is("Ctrl") || is("Control") {
        Some(Modifier::Ctrl)
    } else if is("Shift") {
        Some(Modifier::Shift)
    } else {
        None
    }
}

/// The key `name` writes: `code:N` or a keysym name.
fn trigger_named(name: &str) -> Result<Trigger, BindingError> {
    if let Some(number) = name
        .get(..CODE_PREFIX.len())
        .filter(|prefix| prefix.eq_ignore_ascii_case(CODE_PREFIX))
        .map(|_| &name[CODE_PREFIX.len()..])
    {
        return match number.parse::<u32>() {
            Ok(code) if code >= 8 => Ok(Trigger::Code(Keycode::new(code))),
            _ => Err(BindingError::BadKeycode(name.into())),
        };
    }
    keysym_named(name)
        .map(Trigger::Key)
        .ok_or_else(|| BindingError::UnknownKey(name.into()))
}

/// The keysym named `name` (in its case if that names one, else in any case), with a
/// single letter read as its key's (lower case) keysym.
fn keysym_named(name: &str) -> Option<Keysym> {
    // xkbcommon cannot take a name with a NUL.
    if name.contains('\0') {
        return None;
    }
    let name = match name.as_bytes() {
        [letter] if letter.is_ascii_alphabetic() => name.to_ascii_lowercase(),
        _ => name.to_owned(),
    };
    [xkb::KEYSYM_NO_FLAGS, xkb::KEYSYM_CASE_INSENSITIVE]
        .into_iter()
        .map(|flags| xkb::keysym_from_name(&name, flags))
        .find(|sym| *sym != Keysym::NoSymbol)
}

#[cfg(test)]
mod tests {
    use smithay::input::keyboard::{Keycode, Keysym, keysyms};

    use super::{BindingError, BindingFlags, BindingSpec, ModKey, Mods, Trigger};

    fn key(raw: u32) -> Trigger {
        Trigger::Key(Keysym::new(raw))
    }

    fn mods(ctrl: bool, alt: bool, shift: bool, logo: bool) -> Mods {
        Mods {
            ctrl,
            alt,
            shift,
            logo,
        }
    }

    #[test]
    fn mod_is_the_mod_key_and_the_key_is_a_keysym_name() {
        let spec = BindingSpec::parse("Mod+Shift+Return", ModKey::Super).expect("a binding");
        assert_eq!(spec.trigger, key(keysyms::KEY_Return));
        assert_eq!(spec.mods, mods(false, false, true, true));
        assert_eq!(spec.flags, BindingFlags::default());

        let spec = BindingSpec::parse("Mod+Return", ModKey::Alt).expect("a binding");
        assert_eq!(spec.mods, mods(false, true, false, false));

        let spec = BindingSpec::parse("ctrl+ALT+BackSpace", ModKey::Super).expect("a binding");
        assert_eq!(spec.trigger, key(keysyms::KEY_BackSpace));
        assert_eq!(spec.mods, mods(true, true, false, false));
    }

    #[test]
    fn a_letter_is_its_key_and_a_name_may_be_in_any_case() {
        let upper = BindingSpec::parse("Super+Q", ModKey::Super).expect("a binding");
        let lower = BindingSpec::parse("Super+q", ModKey::Super).expect("a binding");
        assert_eq!(upper.trigger, key(keysyms::KEY_q));
        assert_eq!(lower, upper);
        let spec = BindingSpec::parse("Alt+escape", ModKey::Super).expect("a binding");
        assert_eq!(spec.trigger, key(keysyms::KEY_Escape));
    }

    #[test]
    fn a_key_may_be_written_by_its_xkb_keycode() {
        let spec = BindingSpec::parse("Mod+code:49", ModKey::Super).expect("a binding");
        assert_eq!(spec.trigger, Trigger::Code(Keycode::new(49)));
        assert_eq!(spec.mods, mods(false, false, false, true));
        let spec = BindingSpec::parse("Code:8", ModKey::Super).expect("a binding");
        assert_eq!(spec.trigger, Trigger::Code(Keycode::new(8)));
    }

    #[test]
    fn a_binding_that_cannot_be_read_says_why() {
        let parse = |s| BindingSpec::parse(s, ModKey::Super);
        assert_eq!(parse(""), Err(BindingError::EmptyPart));
        assert_eq!(parse("Mod++"), Err(BindingError::EmptyPart));
        assert_eq!(
            parse("Hyper+a"),
            Err(BindingError::UnknownModifier("Hyper".into()))
        );
        assert_eq!(
            parse("Mod+Super+a"),
            Err(BindingError::RepeatedModifier("Super".into()))
        );
        assert_eq!(
            parse("Mod+NoSuchKey"),
            Err(BindingError::UnknownKey("NoSuchKey".into()))
        );
        assert_eq!(parse("Mod+Shift"), Err(BindingError::ModifiersOnly));
        for keys in [
            "Super_L",
            "super_l",
            "Mod+Shift_L",
            "Ctrl+Control_R",
            "Alt_L",
            "ISO_Level3_Shift",
            "Caps_Lock",
        ] {
            assert_eq!(parse(keys), Err(BindingError::ModifiersOnly), "{keys}");
        }
        for bad in ["code:", "code:7", "code:-1", "code:x", "code:4294967296"] {
            assert_eq!(
                parse(bad),
                Err(BindingError::BadKeycode(bad.into())),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_modifier_key_is_no_binding_of_its_own() {
        for name in ["Mod+Super_L", "Shift_R", "Ctrl+Alt_L", "ISO_Level3_Shift"] {
            assert_eq!(
                BindingSpec::parse(name, ModKey::Super),
                Err(BindingError::ModifiersOnly),
                "{name}"
            );
        }
    }

    #[test]
    fn keys_that_are_only_watched_may_be_a_modifiers_own() {
        let watched = |s| BindingSpec::parse_watched(s, ModKey::Super);
        let right = watched("Control_R").expect("a key");
        assert_eq!(right.trigger, key(keysyms::KEY_Control_R));
        assert_eq!(right.mods, Mods::default());
        assert_eq!(
            watched("Mod+F9"),
            BindingSpec::parse("Mod+F9", ModKey::Super)
        );
        assert_eq!(watched("Ctrl"), Err(BindingError::ModifiersOnly));
        assert_eq!(watched("Mod+Ctrl"), Err(BindingError::ModifiersOnly));
    }

    #[test]
    fn keys_are_written_as_they_are_read() {
        for (keys, m, written) in [
            (
                "shift+ctrl+alt+super+Q",
                ModKey::Super,
                "Super+Ctrl+Alt+Shift+q",
            ),
            ("Mod+F9", ModKey::Super, "Super+F9"),
            ("Mod+F9", ModKey::Alt, "Alt+F9"),
            ("CTRL+ALT+return", ModKey::Super, "Ctrl+Alt+Return"),
            ("Code:49", ModKey::Super, "code:49"),
        ] {
            let spec = BindingSpec::parse(keys, m).expect("a binding");
            assert_eq!(spec.to_string(), written);
            assert_eq!(BindingSpec::parse(written, m), Ok(spec));
        }
    }

    #[test]
    fn modifiers_are_within_themselves_and_more() {
        let ctrl = mods(true, false, false, false);
        let ctrl_shift = mods(true, false, true, false);
        assert!(ctrl.within(ctrl) && ctrl.within(ctrl_shift));
        assert!(Mods::default().within(ctrl));
        assert!(!ctrl_shift.within(ctrl) && !ctrl.within(Mods::default()));
    }

    #[test]
    fn the_same_keys_are_the_same_trigger_and_modifiers_whatever_the_flags() {
        let parse = |s| BindingSpec::parse(s, ModKey::Super).expect("a binding");
        let mut repeating = parse("Mod+Q");
        repeating.flags.repeat = true;
        assert!(parse("Mod+Q").same_keys(&repeating));
        assert!(!parse("Mod+Q").same_keys(&parse("Mod+Shift+Q")));
        assert!(!parse("Mod+Q").same_keys(&parse("Mod+W")));
        assert!(!parse("Mod+code:24").same_keys(&parse("Mod+Q")));
    }

    /// CP-M2-1 N2: the modifiers the keys held down hold, by their first-level keysyms (an
    /// xkb option that makes Caps Lock a Control gives it Control_L).
    #[test]
    fn the_modifiers_held_are_those_of_the_modifier_keys_down() {
        let held = |syms: &[u32]| Mods::held_by(syms.iter().map(|&raw| Keysym::new(raw)));
        assert_eq!(
            held(&[keysyms::KEY_Control_L, keysyms::KEY_Alt_R, keysyms::KEY_a]),
            mods(true, true, false, false)
        );
        assert_eq!(
            held(&[keysyms::KEY_Shift_R, keysyms::KEY_Super_L]),
            mods(false, false, true, true)
        );
        assert_eq!(
            held(&[
                keysyms::KEY_Control_R,
                keysyms::KEY_Meta_L,
                keysyms::KEY_Super_R
            ]),
            mods(true, true, false, true)
        );
        assert_eq!(
            held(&[
                keysyms::KEY_ISO_Level3_Shift,
                keysyms::KEY_Caps_Lock,
                keysyms::KEY_F1
            ]),
            Mods::default(),
            "no modifier binds with these"
        );
    }
}

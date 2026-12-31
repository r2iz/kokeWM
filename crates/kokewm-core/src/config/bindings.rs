// SPDX-License-Identifier: GPL-3.0-or-later
//! `[bindings]`: what `Mod` stands for, the configured bindings over the defaults of
//! appendix A, and the Config tier of the binding table they make (m2-plan 3.5, 3.6).
//!
//! A configured binding replaces the default of the same keys, and `"none"` removes one.
//! `mod = "auto"` is Super on the TTY and, nested, what the host allows: Super when the
//! host can be asked to pass its shortcuts, Alt when it cannot, and then the host keeps
//! Alt+Tab, Alt+Escape, Alt+F4 and Ctrl+Alt+BackSpace, which are refused here.

use std::collections::BTreeMap;

use garde::Validate;
use serde::Deserialize;

use super::{Problem, validate_section};
use crate::input::binding::{
    Action, BindingFlags, BindingSpec, Crossing, EmergencyAction, ModKey, Shared, Tier,
};
use crate::input::table::{BindingRefused, BindingTable};

/// The highest VT a binding may switch to (the kernel's MAX_NR_CONSOLES).
pub(super) const MAX_VT: u32 = 63;

/// The keys a host compositor that cannot be asked to pass its shortcuts keeps for itself
/// (m2-plan 3.6).
const HOST_KEYS: [&str; 4] = ["Alt+Tab", "Alt+Escape", "Alt+F4", "Ctrl+Alt+BackSpace"];

/// `[bindings] mod`.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "lowercase")]
pub(crate) enum ModSetting {
    Super,
    Alt,
    /// As the backend says (see [`ModContext`]).
    #[default]
    Auto,
}

/// What the backend says about the keyboard it shares (m2-plan 3.6).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModContext {
    /// kokeWM has the keyboard to itself.
    Tty,
    /// A host compositor shares it. `host_mod` is the Mod the host allows (its `HostCaps`):
    /// Super when kokeWM's window can ask it to pass its shortcuts, Alt when not.
    Nested { host_mod: ModKey },
}

impl ModSetting {
    /// The key `Mod` stands for with this setting under `cx`.
    pub(crate) fn resolve(self, cx: ModContext) -> ModKey {
        match (self, cx) {
            (Self::Super, _) | (Self::Auto, ModContext::Tty) => ModKey::Super,
            (Self::Alt, _) => ModKey::Alt,
            (Self::Auto, ModContext::Nested { host_mod }) => host_mod,
        }
    }
}

/// What a configured binding does (the Config tier's actions; volume and brightness keys
/// spawn their commands).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BindingAction {
    /// Starts the command (an argument vector).
    Spawn(Vec<String>),
    /// Ends the session once pressed twice within 2 s (`input::exit`).
    Exit,
    ReloadConfig,
    SwitchVt(u32),
    /// Wayfire's fast-switcher: the next window while the keys' modifier is held, or the one
    /// before (`backward`).
    FastSwitcher {
        backward: bool,
    },
    /// Wayfire's expo: the output's groups side by side.
    Expo,
    /// Wayfire's switcher: the windows on a row while the keys' modifier is held, from the
    /// next one, or the one before (`backward`).
    Switcher {
        backward: bool,
    },
    /// Wayfire's wrot reset: every window straight again (`all`), or the focused one.
    Straighten {
        all: bool,
    },
    /// Wayfire's annotate clear: the output under the pointer shows no line.
    ClearAnnotations,
    /// Wayfire's fisheye toggle: the lens goes on the output under the pointer, or off.
    ToggleFisheye,
    /// The switchable shares show this from now on (ADR-051).
    Share(Shared),
    /// Over to the first virtual output, or back to the monitors (ADR-051).
    Cross(Crossing),
}

impl BindingAction {
    /// The action of the binding table. A VT switch is the one of the emergency
    /// combinations (Ctrl+Alt+F1–F12), on keys of the configuration's choice.
    pub(super) fn action(&self) -> Action {
        match self {
            Self::Spawn(argv) => Action::Spawn(argv.clone()),
            Self::Exit => Action::Exit,
            Self::ReloadConfig => Action::ReloadConfig,
            Self::SwitchVt(vt) => Action::Emergency(EmergencyAction::SwitchVt(*vt)),
            Self::FastSwitcher { backward } => Action::FastSwitcher {
                backward: *backward,
            },
            Self::Expo => Action::Expo,
            Self::Switcher { backward } => Action::Switcher {
                backward: *backward,
            },
            Self::Straighten { all } => Action::Straighten { all: *all },
            Self::ClearAnnotations => Action::ClearAnnotations,
            Self::ToggleFisheye => Action::ToggleFisheye,
            Self::Share(shared) => Action::Share(*shared),
            Self::Cross(crossing) => Action::Cross(*crossing),
        }
    }
}

/// One `[bindings]` entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BindingEntry {
    /// As written (`Mod+Shift+Return`): read with the backend's Mod when declared.
    pub(crate) keys: String,
    /// `None` (`"none"`) removes the default binding of these keys.
    pub(crate) action: Option<BindingAction>,
    pub(crate) flags: BindingFlags,
}

/// `[bindings]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BindingsConfig {
    pub(crate) mod_setting: ModSetting,
    /// The configured bindings, in the order of their keys; the defaults of appendix A
    /// ([`defaults`]) apply where these do not bind the same keys.
    pub(crate) entries: Vec<BindingEntry>,
}

/// A binding that is not declared, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RefusedBinding {
    /// As written.
    pub(crate) keys: String,
    pub(crate) reason: String,
}

/// Whom the switcher's default keys (Alt+Tab, Alt+Shift+Tab: [`yielding_defaults`]) are for.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SwitcherKeys {
    /// The switcher's (it may run).
    Switcher,
    /// The policy's cycle: the switcher may not run (ADR-027 decision 12's table).
    Policy,
}

/// The Config tier of the binding table, and the bindings it refused.
#[derive(Clone, Debug)]
pub(crate) struct ConfigBindings {
    pub(crate) table: BindingTable,
    pub(crate) refused: Vec<RefusedBinding>,
}

impl BindingsConfig {
    /// Declares the configured bindings and the defaults they leave in a binding table
    /// whose Mod is the setting's under `cx`: a table of the Config tier only, on which
    /// the policy's bindings are declared next.
    pub(crate) fn table(&self, cx: ModContext) -> ConfigBindings {
        self.table_with(cx, SwitcherKeys::Switcher)
    }

    /// As [`Self::table`], the switcher's default keys for `switcher_keys` (left out of the
    /// table when they are the policy's).
    pub(crate) fn table_with(&self, cx: ModContext, switcher_keys: SwitcherKeys) -> ConfigBindings {
        let mod_key = self.mod_setting.resolve(cx);
        let host_keys: Vec<BindingSpec> = match cx {
            ModContext::Nested {
                host_mod: ModKey::Alt,
            } => HOST_KEYS
                .iter()
                .map(|keys| BindingSpec::parse(keys, mod_key).expect("the host's keys read"))
                .collect(),
            ModContext::Tty | ModContext::Nested { .. } => Vec::new(),
        };
        let mut declaring = Declaring {
            table: BindingTable::new(mod_key),
            host_keys,
            configured: Vec::new(),
            refused: Vec::new(),
        };
        for entry in &self.entries {
            if let Err(reason) = declaring.configured(entry) {
                declaring.refuse(entry, reason);
            }
        }
        for entry in defaults() {
            if let Err(reason) = declaring.default(&entry) {
                declaring.refuse(&entry, reason);
            }
        }
        for entry in yielding_defaults() {
            let switcher = matches!(entry.action, Some(BindingAction::Switcher { .. }));
            if switcher && switcher_keys == SwitcherKeys::Policy {
                continue;
            }
            let _left_out = declaring.default(&entry);
        }
        ConfigBindings {
            table: declaring.table,
            refused: declaring.refused,
        }
    }
}

/// A modifier setting and bindings keyed by shortcuts such as `Mod+Return`.
#[derive(Default, Deserialize)]
#[cfg_attr(
    test,
    derive(schemars::JsonSchema),
    schemars(rename = "BindingSettings")
)]
pub(super) struct Settings {
    /// The modifier behind `Mod`. Automatic selection uses Super on a TTY and the host's choice when nested.
    #[serde(default, rename = "mod")]
    #[cfg_attr(test, schemars(extend("default" = "auto")))]
    mod_setting: ModSetting,
    #[serde(flatten)]
    entries: BTreeMap<String, BindingValue>,
}

impl Settings {
    pub(super) fn into_config(self, problems: &mut Vec<Problem>) -> BindingsConfig {
        let entries = self
            .entries
            .into_iter()
            .filter_map(|(keys, value)| value.into_entry(keys, problems))
            .collect();
        let config = BindingsConfig {
            mod_setting: self.mod_setting,
            entries,
        };
        for refused in config.table(ModContext::Tty).refused {
            problems.push(Problem {
                path: binding_path(&refused.keys),
                message: refused.reason,
            });
        }
        config
    }
}

/// A binding table being filled: the configured bindings first, then the defaults whose
/// keys they leave.
struct Declaring {
    table: BindingTable,
    /// Refused because a host keeps them.
    host_keys: Vec<BindingSpec>,
    /// The keys of the configured bindings so far, `"none"` included.
    configured: Vec<BindingSpec>,
    refused: Vec<RefusedBinding>,
}

impl Declaring {
    fn configured(&mut self, entry: &BindingEntry) -> Result<(), String> {
        let spec = self.spec(entry)?;
        if self.configured.iter().any(|keys| keys.same_keys(&spec)) {
            return Err(BindingRefused::Held(Tier::Config).to_string());
        }
        if let Some(action) = &entry.action {
            self.table
                .insert(Tier::Config, spec, action.action())
                .map_err(|e| e.to_string())?;
        }
        self.configured.push(spec);
        Ok(())
    }

    /// Declares `entry` unless a configured binding has its keys.
    fn default(&mut self, entry: &BindingEntry) -> Result<(), String> {
        let spec = self.spec(entry)?;
        let action = entry.action.as_ref().expect("a default binding acts");
        if self.configured.iter().any(|keys| keys.same_keys(&spec)) {
            return Ok(());
        }
        self.table
            .insert(Tier::Config, spec, action.action())
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// The keys and flags of `entry` with the table's Mod, unless a host keeps them.
    fn spec(&self, entry: &BindingEntry) -> Result<BindingSpec, String> {
        let spec = BindingSpec {
            flags: entry.flags,
            ..BindingSpec::parse(&entry.keys, self.table.mod_key()).map_err(|e| e.to_string())?
        };
        if self.host_keys.iter().any(|keys| keys.same_keys(&spec)) {
            return Err(
                "the host compositor keeps these keys: it cannot be asked to pass \
                        its shortcuts"
                    .into(),
            );
        }
        Ok(spec)
    }

    fn refuse(&mut self, entry: &BindingEntry, reason: String) {
        self.refused.push(RefusedBinding {
            keys: entry.keys.clone(),
            reason,
        });
    }
}

/// An action name, "none" to remove a default, or a table with one action and optional flags.
#[derive(Deserialize, Validate)]
#[serde(deny_unknown_fields)]
#[garde(allow_unvalidated)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
enum BindingValue {
    #[serde(rename = "none")]
    Unbind,
    #[serde(untagged)]
    Named(NamedAction),
    #[serde(untagged)]
    #[cfg_attr(test, schemars(extend("oneOf" = [
        {"required": ["spawn"]}, {"required": ["vt"]}, {"required": ["action"]}
    ])))]
    Table {
        /// Program and arguments to start, without a shell.
        #[garde(inner(custom(valid_command)))]
        #[cfg_attr(test, schemars(transform = command_schema))]
        spawn: Option<Vec<String>>,
        /// Virtual terminal to switch to.
        #[garde(range(min = 1, max = MAX_VT))]
        vt: Option<u32>,
        /// Built-in action to invoke.
        action: Option<NamedAction>,
        /// Repeat while the key is held. Exit requires two distinct presses.
        #[serde(default)]
        repeat: bool,
        /// Allow this shortcut while the screen is locked. Exit is always disabled then.
        #[serde(default)]
        when_locked: bool,
        /// Allow this shortcut while a client inhibits shortcuts.
        #[serde(default)]
        when_inhibited: bool,
        /// Explicitly claim a key normally reserved for the input method.
        #[serde(default)]
        ime_key: bool,
    },
}

/// Built-in actions available in both the short and table forms of a binding.
#[derive(Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
#[serde(field_identifier, rename_all = "kebab-case")]
enum NamedAction {
    Exit,
    ReloadConfig,
    FastSwitcher,
    FastSwitcherBackward,
    Expo,
    Switcher,
    SwitcherBackward,
    WrotReset,
    WrotResetOne,
    AnnotateClear,
    FisheyeToggle,
    ShareFocusedWindow,
    ShareFocusedOutput,
    ShareNothing,
    SendToVirtualOutput,
    PointerToVirtualOutput,
}

impl From<NamedAction> for BindingAction {
    fn from(action: NamedAction) -> Self {
        match action {
            NamedAction::Exit => Self::Exit,
            NamedAction::ReloadConfig => Self::ReloadConfig,
            NamedAction::FastSwitcher => Self::FastSwitcher { backward: false },
            NamedAction::FastSwitcherBackward => Self::FastSwitcher { backward: true },
            NamedAction::Expo => Self::Expo,
            NamedAction::Switcher => Self::Switcher { backward: false },
            NamedAction::SwitcherBackward => Self::Switcher { backward: true },
            NamedAction::WrotReset => Self::Straighten { all: true },
            NamedAction::WrotResetOne => Self::Straighten { all: false },
            NamedAction::AnnotateClear => Self::ClearAnnotations,
            NamedAction::FisheyeToggle => Self::ToggleFisheye,
            NamedAction::ShareFocusedWindow => Self::Share(Shared::FocusedWindow),
            NamedAction::ShareFocusedOutput => Self::Share(Shared::FocusedOutput),
            NamedAction::ShareNothing => Self::Share(Shared::Nothing),
            NamedAction::SendToVirtualOutput => Self::Cross(Crossing::Window),
            NamedAction::PointerToVirtualOutput => Self::Cross(Crossing::Pointer),
        }
    }
}

pub(super) fn valid_command(argv: &[String], _: &()) -> garde::Result {
    match argv.first() {
        None => Err(garde::Error::new("the command is empty")),
        Some(program) if program.is_empty() => {
            Err(garde::Error::new("the program is an empty string"))
        }
        Some(_) if argv.iter().any(|arg| arg.contains('\0')) => Err(garde::Error::new(
            "an argument: a NUL character cannot be used",
        )),
        Some(_) => Ok(()),
    }
}

/// What [`valid_command`] takes, for the editors.
#[cfg(test)]
pub(super) fn command_schema(schema: &mut schemars::Schema) {
    let argument = serde_json::json!({ "type": "string", "pattern": r"^[^\u0000]*$" });
    let mut program = argument.clone();
    program["minLength"] = 1.into();
    schema.insert("minItems".into(), 1.into());
    schema.insert("prefixItems".into(), vec![program].into());
    schema.insert("items".into(), argument);
}

const ONE_ACTION: &str = "a binding takes exactly one of spawn, vt and action";

impl BindingValue {
    fn into_entry(self, keys: String, problems: &mut Vec<Problem>) -> Option<BindingEntry> {
        let before = problems.len();
        validate_section(&binding_path(&keys), &self, problems);
        let (action, flags) = match self {
            Self::Unbind => (None, BindingFlags::default()),
            Self::Named(name) => (Some(name.into()), BindingFlags::default()),
            Self::Table {
                spawn,
                vt,
                action,
                repeat,
                when_locked,
                when_inhibited,
                ime_key,
            } => {
                let action = match (spawn, vt, action) {
                    (Some(argv), None, None) => BindingAction::Spawn(argv),
                    (None, Some(vt), None) => BindingAction::SwitchVt(vt),
                    (None, None, Some(name)) => name.into(),
                    _ => {
                        problems.push(Problem {
                            path: binding_path(&keys),
                            message: ONE_ACTION.into(),
                        });
                        return None;
                    }
                };
                if action == BindingAction::Exit && when_locked {
                    problems.push(Problem {
                        path: format!("{}.when_locked", binding_path(&keys)),
                        message: "exit never applies while the screen is locked".into(),
                    });
                }
                if action == BindingAction::Exit && repeat {
                    problems.push(Problem {
                        path: format!("{}.repeat", binding_path(&keys)),
                        message: "exit never repeats: it asks for two presses within 2 s".into(),
                    });
                }
                (
                    Some(action),
                    BindingFlags {
                        repeat,
                        when_locked,
                        when_inhibited,
                        ime_key,
                    },
                )
            }
        };
        (problems.len() == before).then_some(BindingEntry {
            keys,
            action,
            flags,
        })
    }
}

pub(super) fn key_segment(key: &str) -> String {
    if !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        key.to_owned()
    } else {
        format!("{key:?}")
    }
}

fn binding_path(keys: &str) -> String {
    format!("bindings.{}", key_segment(keys))
}

/// Recover independent entries after a decode error so the table still checks their keys together.
pub(super) fn diagnose(table: &toml::Table, problems: &mut Vec<Problem>) {
    let mut settings = Settings::default();
    for (keys, value) in table {
        if keys == "mod" {
            match value.clone().try_into() {
                Ok(setting) => settings.mod_setting = setting,
                Err(error) => problems.push(Problem {
                    path: "bindings.mod".into(),
                    message: error.message().into(),
                }),
            }
            continue;
        }
        let binding = match value.clone().try_into::<BindingValue>() {
            Ok(binding) => binding,
            Err(_) => {
                let Some(fields) = value.as_table() else {
                    problems.push(Problem {
                        path: binding_path(keys),
                        message: "expected an action name, \"none\" or a binding table".into(),
                    });
                    continue;
                };
                let Some(binding) = recover_table(keys, fields, problems) else {
                    continue;
                };
                binding
            }
        };
        settings.entries.insert(keys.clone(), binding);
    }
    settings.into_config(problems);
}

/// Untagged alternatives report one error for the whole binding. Decode its fields separately
/// to identify each bad field and keep checking the others together.
fn recover_table(
    keys: &str,
    fields: &toml::Table,
    problems: &mut Vec<Problem>,
) -> Option<BindingValue> {
    let path = binding_path(keys);
    let mut usable = toml::Table::new();
    for (field, value) in fields {
        let single = toml::Table::from_iter([(field.clone(), value.clone())]);
        if single.try_into::<BindingValue>().is_ok() {
            usable.insert(field.clone(), value.clone());
        } else {
            let field_path = format!("{path}.{}", key_segment(field));
            // The command is reported as a unit even if the schema singles out an argument.
            if field == "spawn" {
                let argument = format!("{field_path}[");
                for problem in problems
                    .iter_mut()
                    .filter(|p| p.path.starts_with(&argument))
                {
                    problem.path.truncate(field_path.len());
                }
            }
            problems.push(Problem {
                path: field_path,
                message: "unknown binding field or invalid value".into(),
            });
        }
    }
    let actions = ["spawn", "vt", "action"];
    let given = actions
        .iter()
        .filter(|field| fields.contains_key(**field))
        .count();
    if given == 1 && !actions.iter().any(|field| usable.contains_key(*field)) {
        return None;
    }
    let binding = usable.try_into::<BindingValue>().ok()?;
    if given != 1 {
        validate_section(&path, &binding, problems);
        problems.push(Problem {
            path,
            message: ONE_ACTION.into(),
        });
        return None;
    }
    Some(binding)
}

/// The default bindings of the Config tier (appendix A, as Wayfire has them): exit,
/// the terminal, the launchers, the file manager, the locker, the volume and brightness
/// keys (repeating but mute), Wayfire's expo (m4-plan E9: Super+E, with Mod), wrot's reset
/// of every window (E16), annotate's clear (E19) and the fisheye's toggle (E17).
pub(crate) fn defaults() -> Vec<BindingEntry> {
    let spawn = |keys: &str, argv: &[&str], repeat: bool| BindingEntry {
        keys: keys.into(),
        action: Some(BindingAction::Spawn(
            argv.iter().map(|arg| (*arg).to_owned()).collect(),
        )),
        flags: BindingFlags {
            repeat,
            ..BindingFlags::default()
        },
    };
    vec![
        BindingEntry {
            keys: "Mod+Shift+E".into(),
            action: Some(BindingAction::Exit),
            flags: BindingFlags::default(),
        },
        spawn("Mod+Return", &["alacritty"], false),
        spawn("Mod+R", &["wofi", "--show", "drun"], false),
        spawn("Mod+Shift+Return", &["wofi", "--show", "run"], false),
        spawn("Mod+F", &["dolphin"], false),
        spawn("Mod+Shift+Escape", &["swaylock"], false),
        spawn(
            "XF86AudioRaiseVolume",
            &["amixer", "set", "Master", "5%+"],
            true,
        ),
        spawn(
            "XF86AudioLowerVolume",
            &["amixer", "set", "Master", "5%-"],
            true,
        ),
        spawn(
            "XF86AudioMute",
            &["amixer", "set", "Master", "toggle"],
            false,
        ),
        spawn("XF86MonBrightnessUp", &["light", "-A", "5"], true),
        spawn("XF86MonBrightnessDown", &["light", "-U", "5"], true),
        BindingEntry {
            keys: "Mod+E".into(),
            action: Some(BindingAction::Expo),
            flags: BindingFlags::default(),
        },
        BindingEntry {
            keys: "Ctrl+Super+R".into(),
            action: Some(BindingAction::Straighten { all: false }),
            flags: BindingFlags::default(),
        },
        BindingEntry {
            keys: "Alt+Super+C".into(),
            action: Some(BindingAction::ClearAnnotations),
            flags: BindingFlags::default(),
        },
        BindingEntry {
            keys: "Ctrl+Super+F".into(),
            action: Some(BindingAction::ToggleFisheye),
            flags: BindingFlags::default(),
        },
    ]
}

/// The default bindings that give way (m4-plan E14: Wayfire's fast-switcher, Alt+Escape and
/// Alt+Shift+Escape; E13: its switcher, Alt+Tab and Alt+Shift+Tab, before the policy's
/// Alt+Tab, 12 の 8): declared after [`defaults`], each is left out without a word where it
/// cannot be (a host keeps Alt+Escape and Alt+Tab; with Mod as Alt, the locker's
/// Mod+Shift+Escape has Alt+Shift+Escape).
pub(crate) fn yielding_defaults() -> Vec<BindingEntry> {
    vec![
        BindingEntry {
            keys: "Alt+Tab".into(),
            action: Some(BindingAction::Switcher { backward: false }),
            flags: BindingFlags::default(),
        },
        BindingEntry {
            keys: "Alt+Shift+Tab".into(),
            action: Some(BindingAction::Switcher { backward: true }),
            flags: BindingFlags::default(),
        },
        BindingEntry {
            keys: "Alt+Escape".into(),
            action: Some(BindingAction::FastSwitcher { backward: false }),
            flags: BindingFlags::default(),
        },
        BindingEntry {
            keys: "Alt+Shift+Escape".into(),
            action: Some(BindingAction::FastSwitcher { backward: true }),
            flags: BindingFlags::default(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use koke_time::MonoTime;
    use smithay::input::keyboard::{Keycode, Keysym, keysyms};

    use super::{
        BindingAction, BindingEntry, BindingsConfig, ModContext, ModSetting, SwitcherKeys, defaults,
    };
    use crate::input::KeyInput;
    use crate::input::binding::{Action, BindingFlags, EmergencyAction, ModKey, Mods, Tier};
    use crate::input::table::BindingTable;

    #[test]
    fn the_binding_schema_distinguishes_mod_and_dynamic_keys() {
        use serde_json::json;

        let schema = schemars::schema_for!(super::Settings);
        let validator = jsonschema::validator_for(&schema.to_value()).unwrap();
        assert!(validator.is_valid(&json!({
            "mod": "alt", "Mod+Return": {"spawn": ["foot"]}, "Mod+F": "none",
            "Mod+code:49": "expo", "Henkan": {"action": "switcher", "ime_key": true}
        })));
        for invalid in [
            json!({"mod": "exit"}),
            json!({"Mod+Return": "alt"}),
            json!({"Mod+Return": {"action": "none"}}),
            json!({"Mod+Return": {"spawn": ["foot"], "sticky": true}}),
            json!({"Mod+Return": {"spawn": [], "vt": 1}}),
            json!({"Mod+Return": {"repeat": true}}),
            json!({"Mod+Return": {"vt": 64}}),
        ] {
            assert!(!validator.is_valid(&invalid), "{invalid}");
        }
    }

    #[test]
    fn a_modifier_is_a_string_and_a_binding_is_never_an_array() {
        for text in [r#"mod = { alt = {} }"#, r#""Mod+F" = [["foot"]]"#] {
            assert!(toml::from_str::<super::Settings>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn bindings_report_each_bad_field_even_when_other_entries_cannot_decode() {
        let Err(super::super::ConfigError::Invalid(problems)) = super::super::parse(
            r#"[bindings]
            mod = "alt"
            "Alt+Q" = "none"
            "Mod+q" = "exit"
            "Mod+A" = { action = "none" }
            "Mod+B" = { action = "exit", when_locked = true, repeat = true }
            "Mod+C" = { spawn = ["foot", "a\u0000b"], "bad.key" = 1 }
            "Mod+D" = { vt = 0, repeat = 1 }
            "Mod+E" = { spawn = ["foot", 1] }
            "Mod+F" = [["foot"]]
            "Mod+G" = { action = "lock", vt = 100 }
            "Mod+H" = { spawn = [] }
            "#,
        ) else {
            panic!("invalid bindings");
        };
        let mut paths: Vec<_> = problems.iter().map(|p| p.path.as_str()).collect();
        paths.sort_unstable();
        assert_eq!(
            paths,
            [
                r#"bindings."Mod+A".action"#,
                r#"bindings."Mod+B".repeat"#,
                r#"bindings."Mod+B".when_locked"#,
                r#"bindings."Mod+C"."bad.key""#,
                r#"bindings."Mod+C".spawn"#,
                r#"bindings."Mod+D".repeat"#,
                r#"bindings."Mod+D".vt"#,
                r#"bindings."Mod+E".spawn"#,
                r#"bindings."Mod+F""#,
                r#"bindings."Mod+G""#,
                r#"bindings."Mod+G".action"#,
                r#"bindings."Mod+G".vt"#,
                r#"bindings."Mod+H".spawn"#,
                r#"bindings."Mod+q""#,
            ],
            "{problems:?}"
        );
    }

    const CONTEXTS: [ModContext; 3] = [
        ModContext::Tty,
        ModContext::Nested {
            host_mod: ModKey::Super,
        },
        ModContext::Nested {
            host_mod: ModKey::Alt,
        },
    ];

    fn mods(ctrl: bool, alt: bool, shift: bool, logo: bool) -> Mods {
        Mods {
            ctrl,
            alt,
            shift,
            logo,
        }
    }

    /// What `table` does for the key `sym` (keycode `code`) with `held`.
    fn action_of(table: &BindingTable, code: u32, held: Mods, sym: u32) -> Option<Action> {
        let syms = [Keysym::new(sym)];
        let key = KeyInput {
            code: Keycode::new(code),
            pressed: true,
            mods: held,
            syms: &syms,
            raw_syms: &syms,
            time: MonoTime::ORIGIN,
        };
        table.find(&key, |_| true).map(|b| {
            assert_eq!(b.tier, Tier::Config);
            b.action.clone()
        })
    }

    fn spawn(argv: &[&str]) -> Action {
        Action::Spawn(argv.iter().map(|s| (*s).to_owned()).collect())
    }

    fn entry(keys: &str, action: Option<BindingAction>) -> BindingEntry {
        BindingEntry {
            keys: keys.into(),
            action,
            flags: BindingFlags::default(),
        }
    }

    fn config(mod_setting: ModSetting, entries: Vec<BindingEntry>) -> BindingsConfig {
        BindingsConfig {
            mod_setting,
            entries,
        }
    }

    /// m4-plan E14: Alt+Escape and Alt+Shift+Escape are the fast switcher's, unless they
    /// cannot be: with Mod as Alt the locker keeps Alt+Shift+Escape, and a host that keeps
    /// Alt+Escape keeps it; either gives way without a refusal.
    #[test]
    fn the_fast_switchers_defaults_give_way() {
        let escape = |t: &BindingTable, shift| {
            action_of(t, 9, mods(false, true, shift, false), keysyms::KEY_Escape)
        };
        let tty = config(ModSetting::Auto, Vec::new()).table(ModContext::Tty);
        assert_eq!(
            escape(&tty.table, false),
            Some(Action::FastSwitcher { backward: false })
        );
        assert_eq!(
            escape(&tty.table, true),
            Some(Action::FastSwitcher { backward: true })
        );
        let host = ModContext::Nested {
            host_mod: ModKey::Alt,
        };
        let alt = config(ModSetting::Auto, Vec::new()).table(host);
        assert!(alt.refused.is_empty(), "{:?}", alt.refused);
        assert_eq!(escape(&alt.table, false), None, "the host keeps it");
        assert_eq!(escape(&alt.table, true), Some(spawn(&["swaylock"])));
    }

    /// ADR-027 decision 12's table: while the switcher may not run, its default keys are left
    /// to the policy (no binding of the Config tier holds them); a configured switcher's keys
    /// stay the configuration's.
    #[test]
    fn the_switchers_default_keys_are_left_to_the_policy_while_it_may_not_run() {
        let tab = |t: &BindingTable, shift| {
            action_of(t, 23, mods(false, true, shift, false), keysyms::KEY_Tab)
        };
        let left =
            config(ModSetting::Auto, Vec::new()).table_with(ModContext::Tty, SwitcherKeys::Policy);
        assert!(left.refused.is_empty(), "{:?}", left.refused);
        assert_eq!(tab(&left.table, false), None);
        assert_eq!(tab(&left.table, true), None);
        let escape = action_of(
            &left.table,
            9,
            mods(false, true, false, false),
            keysyms::KEY_Escape,
        );
        assert_eq!(escape, Some(Action::FastSwitcher { backward: false }));
        let configured = config(
            ModSetting::Super,
            vec![entry(
                "Mod+Tab",
                Some(BindingAction::Switcher { backward: false }),
            )],
        )
        .table_with(ModContext::Tty, SwitcherKeys::Policy);
        assert_eq!(
            action_of(
                &configured.table,
                23,
                mods(false, false, false, true),
                keysyms::KEY_Tab
            ),
            Some(Action::Switcher { backward: false })
        );
    }

    /// m4-plan E9, E13: Mod+E opens the expo; Alt+Tab and Alt+Shift+Tab are the switcher,
    /// before the policy's Alt+Tab (12 の 8), and give way where a host keeps Alt+Tab. The
    /// configuration names them "expo", "switcher" and "switcher-backward".
    #[test]
    fn the_expo_and_the_switchers_defaults() {
        let tab = |t: &BindingTable, shift| {
            action_of(t, 23, mods(false, true, shift, false), keysyms::KEY_Tab)
        };
        let tty = config(ModSetting::Auto, Vec::new()).table(ModContext::Tty);
        assert_eq!(
            action_of(
                &tty.table,
                26,
                mods(false, false, false, true),
                keysyms::KEY_e
            ),
            Some(Action::Expo)
        );
        assert_eq!(
            tab(&tty.table, false),
            Some(Action::Switcher { backward: false })
        );
        assert_eq!(
            tab(&tty.table, true),
            Some(Action::Switcher { backward: true })
        );
        let host = ModContext::Nested {
            host_mod: ModKey::Alt,
        };
        let alt = config(ModSetting::Auto, Vec::new()).table(host);
        assert!(alt.refused.is_empty(), "{:?}", alt.refused);
        assert_eq!(tab(&alt.table, false), None, "the host keeps it");
        assert_eq!(
            action_of(
                &alt.table,
                26,
                mods(false, true, false, false),
                keysyms::KEY_e
            ),
            Some(Action::Expo),
            "Mod is Alt there"
        );
        let named = config(
            ModSetting::Super,
            vec![
                entry("Mod+W", Some(BindingAction::Expo)),
                entry("Mod+Tab", Some(BindingAction::Switcher { backward: false })),
                entry("Alt+Tab", None),
            ],
        )
        .table(ModContext::Tty);
        assert!(named.refused.is_empty(), "{:?}", named.refused);
        assert_eq!(
            action_of(
                &named.table,
                25,
                mods(false, false, false, true),
                keysyms::KEY_w
            ),
            Some(Action::Expo)
        );
        assert_eq!(
            tab(&named.table, false),
            None,
            "\"none\" removes the default"
        );
    }

    /// Ctrl+Super+R straightens only the focused window regardless of Mod.
    /// Super+R launches when Mod is Super and can be bound separately when Mod is Alt.
    #[test]
    fn wrots_reset_is_bound_and_super_r_stays_the_launchers() {
        let r = |t: &BindingTable, ctrl| {
            action_of(t, 27, mods(ctrl, false, false, true), keysyms::KEY_r)
        };
        let tty = config(ModSetting::Auto, Vec::new()).table(ModContext::Tty);
        assert!(tty.refused.is_empty(), "{:?}", tty.refused);
        assert_eq!(r(&tty.table, true), Some(Action::Straighten { all: false }));
        assert_eq!(
            r(&tty.table, false),
            Some(spawn(&["wofi", "--show", "drun"]))
        );
        let alt = config(
            ModSetting::Alt,
            vec![entry(
                "Super+R",
                Some(BindingAction::Straighten { all: false }),
            )],
        )
        .table(ModContext::Tty);
        assert!(alt.refused.is_empty(), "{:?}", alt.refused);
        assert_eq!(r(&alt.table, true), Some(Action::Straighten { all: false }));
        assert_eq!(
            r(&alt.table, false),
            Some(Action::Straighten { all: false })
        );
    }

    #[test]
    fn mod_auto_is_super_on_the_tty_and_what_the_host_allows_nested() {
        assert_eq!(ModSetting::Auto.resolve(ModContext::Tty), ModKey::Super);
        for host_mod in [ModKey::Super, ModKey::Alt] {
            assert_eq!(
                ModSetting::Auto.resolve(ModContext::Nested { host_mod }),
                host_mod
            );
        }
        for cx in CONTEXTS {
            assert_eq!(ModSetting::Super.resolve(cx), ModKey::Super);
            assert_eq!(ModSetting::Alt.resolve(cx), ModKey::Alt);
        }
    }

    #[test]
    fn appendix_a_defaults_are_declared_without_refusals() {
        assert_eq!(defaults().len(), 15);
        for setting in [ModSetting::Auto, ModSetting::Super, ModSetting::Alt] {
            for cx in CONTEXTS {
                let bindings = config(setting, Vec::new()).table(cx);
                assert!(
                    bindings.refused.is_empty(),
                    "{setting:?} {cx:?}: {:?}",
                    bindings.refused
                );
                let m = setting.resolve(cx);
                assert_eq!(bindings.table.mod_key(), m);
                let held = |shift: bool| mods(false, m == ModKey::Alt, shift, m == ModKey::Super);
                let t = &bindings.table;
                // The keycodes are xkb's (evdev + 8) on a us layout.
                assert_eq!(
                    action_of(t, 26, held(true), keysyms::KEY_e),
                    Some(Action::Exit)
                );
                assert_eq!(
                    action_of(t, 36, held(false), keysyms::KEY_Return),
                    Some(spawn(&["alacritty"]))
                );
                assert_eq!(
                    action_of(t, 27, held(false), keysyms::KEY_r),
                    Some(spawn(&["wofi", "--show", "drun"]))
                );
                assert_eq!(
                    action_of(t, 36, held(true), keysyms::KEY_Return),
                    Some(spawn(&["wofi", "--show", "run"]))
                );
                assert_eq!(
                    action_of(t, 41, held(false), keysyms::KEY_f),
                    Some(spawn(&["dolphin"]))
                );
                assert_eq!(
                    action_of(t, 9, held(true), keysyms::KEY_Escape),
                    Some(spawn(&["swaylock"]))
                );
                let none = Mods::default();
                for (code, sym, argv) in [
                    (
                        123,
                        keysyms::KEY_XF86AudioRaiseVolume,
                        &["amixer", "set", "Master", "5%+"][..],
                    ),
                    (
                        122,
                        keysyms::KEY_XF86AudioLowerVolume,
                        &["amixer", "set", "Master", "5%-"],
                    ),
                    (
                        121,
                        keysyms::KEY_XF86AudioMute,
                        &["amixer", "set", "Master", "toggle"],
                    ),
                    (233, keysyms::KEY_XF86MonBrightnessUp, &["light", "-A", "5"]),
                    (
                        232,
                        keysyms::KEY_XF86MonBrightnessDown,
                        &["light", "-U", "5"],
                    ),
                ] {
                    assert_eq!(action_of(t, code, none, sym), Some(spawn(argv)), "{argv:?}");
                }
            }
        }
    }

    #[test]
    fn volume_and_brightness_repeat_and_nothing_else_does() {
        for d in defaults() {
            let repeats = d.keys.starts_with("XF86")
                && !matches!(&d.action, Some(BindingAction::Spawn(argv)) if argv.last().is_some_and(|a| a == "toggle"));
            assert_eq!(d.flags.repeat, repeats, "{}", d.keys);
            assert!(!d.flags.when_locked && !d.flags.when_inhibited && !d.flags.ime_key);
        }
    }

    #[test]
    fn configured_bindings_replace_and_remove_defaults_of_the_same_keys() {
        let bindings = config(
            ModSetting::Auto,
            vec![
                entry(
                    "Super+Return",
                    Some(BindingAction::Spawn(vec!["foot".into()])),
                ),
                entry("Mod+F", None),
                entry("Mod+F2", Some(BindingAction::SwitchVt(2))),
                entry("Mod+Shift+C", Some(BindingAction::ReloadConfig)),
            ],
        )
        .table(ModContext::Tty);
        assert!(bindings.refused.is_empty(), "{:?}", bindings.refused);
        let t = &bindings.table;
        let logo = mods(false, false, false, true);
        assert_eq!(
            action_of(t, 36, logo, keysyms::KEY_Return),
            Some(spawn(&["foot"]))
        );
        assert_eq!(action_of(t, 41, logo, keysyms::KEY_f), None);
        assert_eq!(
            action_of(t, 68, logo, keysyms::KEY_F2),
            Some(Action::Emergency(EmergencyAction::SwitchVt(2)))
        );
        assert_eq!(
            action_of(t, 54, mods(false, false, true, true), keysyms::KEY_c),
            Some(Action::ReloadConfig)
        );
        assert_eq!(
            action_of(t, 26, mods(false, false, true, true), keysyms::KEY_e),
            Some(Action::Exit),
            "the other defaults stay"
        );
    }

    #[test]
    fn a_configured_binding_keeps_its_flags() {
        let mut volume = entry("Mod+Up", Some(BindingAction::Spawn(vec!["wpctl".into()])));
        volume.flags.repeat = true;
        volume.flags.when_locked = true;
        let bindings = config(ModSetting::Super, vec![volume]).table(ModContext::Tty);
        let syms = [Keysym::new(keysyms::KEY_Up)];
        let key = KeyInput {
            code: Keycode::new(111),
            pressed: true,
            mods: mods(false, false, false, true),
            syms: &syms,
            raw_syms: &syms,
            time: MonoTime::ORIGIN,
        };
        let found = bindings.table.find(&key, |_| true).expect("bound");
        assert!(found.spec.flags.repeat && found.spec.flags.when_locked);
    }

    #[test]
    fn refusals_name_the_keys_and_the_reason() {
        let bindings = config(
            ModSetting::Super,
            vec![
                entry("Mod+Ctrl+Shift+P", Some(BindingAction::Exit)),
                entry("Henkan", Some(BindingAction::Exit)),
                entry("Mod+Nope", Some(BindingAction::Exit)),
                entry("Mod+Q", Some(BindingAction::Exit)),
                entry("Super+q", None),
            ],
        )
        .table(ModContext::Tty);
        let refused: Vec<(&str, &str)> = bindings
            .refused
            .iter()
            .map(|r| (r.keys.as_str(), r.reason.as_str()))
            .collect();
        assert_eq!(
            refused,
            [
                (
                    "Mod+Ctrl+Shift+P",
                    "the keys are bound already (in the Emergency tier)"
                ),
                (
                    "Henkan",
                    "the key is the input method's; a binding takes it only if flagged so"
                ),
                ("Mod+Nope", "unknown key \"Nope\""),
                ("Super+q", "the keys are bound already (in the Config tier)"),
            ]
        );
    }

    #[test]
    fn the_host_keeps_its_keys_when_it_cannot_pass_its_shortcuts() {
        let host_keys = || {
            ["Alt+Tab", "Alt+Escape", "Alt+F4", "Ctrl+Alt+BackSpace"]
                .map(|keys| entry(keys, Some(BindingAction::Exit)))
                .to_vec()
        };
        let nested_alt = ModContext::Nested {
            host_mod: ModKey::Alt,
        };
        for setting in [ModSetting::Auto, ModSetting::Super, ModSetting::Alt] {
            let bindings = config(setting, host_keys()).table(nested_alt);
            let refused: Vec<&str> = bindings.refused.iter().map(|r| r.keys.as_str()).collect();
            assert_eq!(
                refused,
                ["Alt+Tab", "Alt+Escape", "Alt+F4", "Ctrl+Alt+BackSpace"],
                "{setting:?}"
            );
            assert!(
                bindings.refused.iter().all(|r| r.reason.contains("host")),
                "{:?}",
                bindings.refused
            );
        }
        // The TTY has no host, and a host that passes its shortcuts keeps none.
        for cx in [
            ModContext::Tty,
            ModContext::Nested {
                host_mod: ModKey::Super,
            },
        ] {
            let bindings = config(ModSetting::Alt, host_keys()).table(cx);
            assert!(
                bindings.refused.is_empty(),
                "{cx:?}: {:?}",
                bindings.refused
            );
        }
    }

    #[test]
    fn keys_that_only_one_mod_can_read_are_refused_under_the_other() {
        // `Alt+Mod+F` holds Alt twice when Mod is Alt.
        let cfg = config(
            ModSetting::Auto,
            vec![entry("Alt+Mod+F", Some(BindingAction::Exit))],
        );
        assert!(cfg.table(ModContext::Tty).refused.is_empty());
        let nested = cfg.table(ModContext::Nested {
            host_mod: ModKey::Alt,
        });
        assert_eq!(nested.refused.len(), 1);
        assert_eq!(nested.refused[0].keys, "Alt+Mod+F");
    }
}

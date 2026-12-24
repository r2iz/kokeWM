// SPDX-License-Identifier: GPL-3.0-or-later
//! `[global_shortcuts]` (ADR-037): the keys of the applications' global shortcuts, by the
//! application's id and the shortcut's (`kokectl shortcuts list` shows both), and whether an
//! application may be given the keys it would like. Which shortcuts there are, and whether
//! other bindings hold the keys, is seen once an application binds them
//! (`app::global_shortcuts`); here the keys are only read.

use std::collections::BTreeMap;

use serde::Deserialize;

use super::Problem;
use super::bindings::key_segment;
use crate::input::binding::{BindingError, BindingFlags, BindingSpec, ModKey, Trigger};
use crate::input::table::is_ime_key;

/// `[global_shortcuts]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GlobalShortcutsConfig {
    /// Give a shortcut the keys its application would like when they are free and safe.
    pub(crate) auto_assign: bool,
    /// Each application's shortcuts.
    apps: BTreeMap<String, BTreeMap<String, ShortcutSetting>>,
}

/// What the user gave a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ShortcutSetting {
    /// No keys, nor those its application would like (`"none"`).
    None,
    Keys(ConfiguredKeys),
}

/// The keys the user gave a shortcut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfiguredKeys {
    /// As written (`Mod+F9`): read with the backend's Mod by [`Self::spec`].
    key: String,
    /// The key goes nowhere else.
    pub(crate) consume: bool,
    when_inhibited: bool,
}

impl GlobalShortcutsConfig {
    /// What the user gave the shortcut `id` of the application `app_id`.
    pub(crate) fn setting(&self, app_id: &str, id: &str) -> Option<&ShortcutSetting> {
        self.apps.get(app_id)?.get(id)
    }

    /// Each application's id and those of its shortcuts the user gave something.
    pub(crate) fn settings(&self) -> impl Iterator<Item = (&str, &str)> {
        self.apps
            .iter()
            .flat_map(|(app, shortcuts)| shortcuts.keys().map(|id| (app.as_str(), id.as_str())))
    }
}

impl ConfiguredKeys {
    /// The keys with `m` as Mod. A key that is only watched may be a modifier's own, or the
    /// input method's.
    pub(crate) fn spec(&self, m: ModKey) -> Result<BindingSpec, BindingError> {
        let spec = if self.consume {
            BindingSpec::parse(&self.key, m)?
        } else {
            BindingSpec::parse_watched(&self.key, m)?
        };
        Ok(BindingSpec {
            flags: BindingFlags {
                when_inhibited: self.when_inhibited,
                ime_key: !self.consume,
                ..BindingFlags::default()
            },
            ..spec
        })
    }

    /// Why the keys cannot be used with `m` as Mod, whatever else is bound.
    fn problem(&self, m: ModKey) -> Option<String> {
        match self.spec(m) {
            Err(BindingError::ModifiersOnly) if self.consume => Some(
                "a modifier alone can only be watched: add consume = false, and name one key \
                 (Control_R)"
                    .into(),
            ),
            Err(e) => Some(e.to_string()),
            Ok(BindingSpec {
                trigger: Trigger::Key(sym),
                ..
            }) if self.consume && is_ime_key(sym) => Some(
                "the key is the input method's: it can only be watched (consume = false)".into(),
            ),
            Ok(_) => None,
        }
    }
}

/// The keys of the applications' global shortcuts, by application id and shortcut id. Both are listed by kokectl shortcuts list.
#[derive(Default, Deserialize)]
#[cfg_attr(
    test,
    derive(schemars::JsonSchema),
    schemars(rename = "GlobalShortcutSettings")
)]
pub(super) struct Settings {
    /// Give shortcuts without keys here those their applications ask for, if they are free and hold Super or both Ctrl and Alt.
    #[serde(default)]
    auto_assign: bool,
    #[serde(flatten)]
    apps: BTreeMap<String, BTreeMap<String, ShortcutValue>>,
}

/// The keys, "none" for no keys, or a table with the keys and flags.
#[derive(Deserialize)]
#[serde(untagged)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
enum ShortcutValue {
    /// Keys as in the bindings, such as "Ctrl+Alt+M", or "none".
    Keys(String),
    #[serde(deserialize_with = "super::wire::table")]
    Table(KeyTable),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(schemars::JsonSchema))]
struct KeyTable {
    /// Keys as in the bindings, such as "Ctrl+Alt+M" or "F13".
    key: String,
    /// Take the key from the focused window. When false, the key also goes on to the window, and may be a modifier ("Control_R").
    #[serde(default = "taken")]
    consume: bool,
    /// Allow this shortcut while a client inhibits shortcuts.
    #[serde(default)]
    when_inhibited: bool,
}

fn taken() -> bool {
    true
}

impl Settings {
    /// The settings, whose keys are read with `m` as Mod for `problems`.
    pub(super) fn into_config(
        self,
        m: ModKey,
        problems: &mut Vec<Problem>,
    ) -> GlobalShortcutsConfig {
        let apps = self
            .apps
            .into_iter()
            .map(|(app, shortcuts)| {
                let shortcuts = shortcuts
                    .into_iter()
                    .map(|(id, value)| {
                        let setting = value.into_setting();
                        if let ShortcutSetting::Keys(keys) = &setting
                            && let Some(message) = keys.problem(m)
                        {
                            let path = [&app, &id].map(|key| key_segment(key)).join(".");
                            problems.push(Problem {
                                path: format!("global_shortcuts.{path}"),
                                message,
                            });
                        }
                        (id, setting)
                    })
                    .collect();
                (app, shortcuts)
            })
            .collect();
        GlobalShortcutsConfig {
            auto_assign: self.auto_assign,
            apps,
        }
    }
}

impl ShortcutValue {
    fn into_setting(self) -> ShortcutSetting {
        match self {
            Self::Keys(key) if key == "none" => ShortcutSetting::None,
            Self::Keys(key) => ShortcutSetting::Keys(ConfiguredKeys {
                key,
                consume: true,
                when_inhibited: false,
            }),
            Self::Table(KeyTable {
                key,
                consume,
                when_inhibited,
            }) => ShortcutSetting::Keys(ConfiguredKeys {
                key,
                consume,
                when_inhibited,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ConfigError, parse};

    fn problems(text: &str) -> Vec<(String, String)> {
        match parse(text) {
            Err(ConfigError::Invalid(problems)) => {
                problems.into_iter().map(|p| (p.path, p.message)).collect()
            }
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn a_shortcuts_keys_are_text_or_a_table_with_flags() {
        let config = parse(
            r#"
            [global_shortcuts."org.example.Talk"]
            mute = "Ctrl+Alt+M"
            deafen = "none"
            "push-to-talk" = { key = "F13", consume = false }
            game = { key = "Mod+F1", when_inhibited = true }
            [global_shortcuts.""]
            "an id with spaces" = "F14"
            "#,
        )
        .expect("a configuration")
        .global_shortcuts;
        assert!(!config.auto_assign, "off unless asked for");
        let keys = |app: &str, id: &str| match config.setting(app, id) {
            Some(ShortcutSetting::Keys(keys)) => {
                let spec = keys.spec(ModKey::Super).expect("keys");
                (spec.to_string(), keys.consume, spec.flags.when_inhibited)
            }
            other => panic!("{id}: {other:?}"),
        };
        let talk = "org.example.Talk";
        assert_eq!(keys(talk, "mute"), ("Ctrl+Alt+m".into(), true, false));
        assert_eq!(keys(talk, "push-to-talk"), ("F13".into(), false, false));
        assert_eq!(keys(talk, "game"), ("Super+F1".into(), true, true));
        assert_eq!(keys("", "an id with spaces"), ("F14".into(), true, false));
        assert_eq!(config.setting(talk, "deafen"), Some(&ShortcutSetting::None));
        assert_eq!(config.setting(talk, "other"), None);
        assert_eq!(config.setting("org.example.Other", "mute"), None);
        assert_eq!(config.settings().count(), 5);
    }

    #[test]
    fn auto_assign_stands_beside_the_applications() {
        let config = parse(
            "[global_shortcuts]\nauto_assign = true\n\
             [global_shortcuts.app]\nauto_assign = 'F13'",
        )
        .expect("a configuration")
        .global_shortcuts;
        assert!(config.auto_assign);
        assert!(config.setting("app", "auto_assign").is_some());
    }

    #[test]
    fn keys_that_cannot_be_read_name_their_shortcut() {
        let text = r#"
            [global_shortcuts."org.example.Talk"]
            a = "Hyper+F9"
            "b c" = "Mod+"
            d = "Control_R"
            e = "Muhenkan"
            f = { key = "Muhenkan", consume = false }
            g = { key = "Control_R", consume = false }
        "#;
        let problems = problems(text);
        let paths: Vec<_> = problems.iter().map(|(path, _)| path.as_str()).collect();
        let at = |id: &str| format!("global_shortcuts.\"org.example.Talk\".{id}");
        assert_eq!(paths, [at("\"b c\""), at("a"), at("d"), at("e")]);
        assert!(problems[2].1.contains("consume = false"), "{problems:?}");
        assert!(problems[3].1.contains("consume = false"), "{problems:?}");
    }

    #[test]
    fn mod_is_the_key_the_bindings_make_it() {
        let with =
            |keys: &str| format!("[bindings]\nmod = 'alt'\n[global_shortcuts.app]\na = '{keys}'");
        parse(&with("Mod+Super+F9")).expect("Alt and Super");
        assert_eq!(problems(&with("Mod+Alt+F9"))[0].0, "global_shortcuts.app.a");
    }

    #[test]
    fn an_unknown_flag_or_another_type_is_refused_where_it_is() {
        for (text, path) in [
            (
                "a = { key = 'F9', consum = false }",
                "global_shortcuts.app.a",
            ),
            ("a = { consume = false }", "global_shortcuts.app.a"),
            ("a = 9", "global_shortcuts.app.a"),
            ("a = ['F9', false, false]", "global_shortcuts.app.a"),
        ] {
            let problems = problems(&format!("[global_shortcuts.app]\n{text}"));
            assert!(
                problems.iter().all(|(at, _)| at.starts_with(path)),
                "{text}: {problems:?}"
            );
        }
        let auto = problems("[global_shortcuts]\nauto_assign = 'yes'");
        assert_eq!(auto[0].0, "global_shortcuts.auto_assign");
    }
}

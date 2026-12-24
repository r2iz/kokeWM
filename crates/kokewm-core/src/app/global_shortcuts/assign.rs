// SPDX-License-Identifier: GPL-3.0-or-later
//! Which keys an application's shortcut gets (ADR-037): those the user gave it in
//! `[global_shortcuts]`, unless an emergency combination or a configured binding holds them;
//! else, with `auto_assign`, those its application would like, if nothing at all holds them
//! and they are no keys a program in front could mean for itself.

use std::collections::{HashMap, HashSet};

use koke_dbus::shortcuts::AskedShortcut;

use crate::config::{GlobalShortcutsConfig, ShortcutSetting};
use crate::input::binding::{BindingSpec, Mods, Tier, Trigger};
use crate::input::table::{BindingTable, is_ime_key};

/// The keys a shortcut has, or why it has none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Assignment {
    pub(super) keys: Option<Given>,
    /// Why the keys the user gave it cannot be used.
    pub(super) problem: Option<String>,
}

/// The keys a shortcut has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Given {
    pub(super) spec: BindingSpec,
    /// The key goes nowhere else.
    pub(super) consume: bool,
    /// The user gave them, rather than `auto_assign`.
    pub(super) configured: bool,
}

impl Assignment {
    /// The keys for people, empty without any.
    pub(super) fn text(&self) -> String {
        self.keys
            .as_ref()
            .map(|given| given.spec.to_string())
            .unwrap_or_default()
    }

    /// Whether the keys are those of `other`, for people.
    pub(super) fn has_keys_of(&self, other: &Self) -> bool {
        match (&self.keys, &other.keys) {
            (Some(own), Some(others)) => own.spec.same_keys(&others.spec),
            (own, others) => own.is_none() && others.is_none(),
        }
    }

    fn refused(problem: String) -> Self {
        Self {
            keys: None,
            problem: Some(problem),
        }
    }
}

/// The keys of the shortcuts `asked` (each its application's id and what it asks for), in
/// their order. A shortcut that is there twice, in two sessions, gets the same keys.
pub(super) fn assign(
    config: &GlobalShortcutsConfig,
    table: &BindingTable,
    asked: &[(&str, &AskedShortcut)],
) -> Vec<Assignment> {
    let mut assigned: Vec<Option<Assignment>> = asked
        .iter()
        .map(|(app_id, shortcut)| configured(config, table, app_id, &shortcut.id))
        .collect();
    if config.auto_assign {
        let keys = |spec: &BindingSpec| (spec.trigger, spec.mods);
        let mut taken: HashSet<_> = (assigned.iter().flatten())
            .filter_map(|assignment| assignment.keys.as_ref())
            .map(|given| keys(&given.spec))
            .collect();
        let mut granted: HashMap<(&str, &str), Assignment> = HashMap::new();
        for ((app_id, shortcut), assignment) in asked.iter().zip(&mut assigned) {
            if assignment.is_some() {
                continue;
            }
            let grant = granted
                .entry((app_id, &shortcut.id))
                .or_insert_with(|| Assignment {
                    keys: liked(shortcut, table)
                        .filter(|spec| taken.insert(keys(spec)))
                        .map(|spec| Given {
                            spec,
                            consume: true,
                            configured: false,
                        }),
                    problem: None,
                });
            *assignment = Some(grant.clone());
        }
    }
    assigned
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect()
}

/// What the user gave the shortcut `id` of `app_id`: `None` when the configuration does not
/// name it.
pub(super) fn configured(
    config: &GlobalShortcutsConfig,
    table: &BindingTable,
    app_id: &str,
    id: &str,
) -> Option<Assignment> {
    let keys = match config.setting(app_id, id)? {
        ShortcutSetting::None => return Some(Assignment::default()),
        ShortcutSetting::Keys(keys) => keys,
    };
    let assignment = match keys.spec(table.mod_key()) {
        // The configuration was read, so they are read here too.
        Err(e) => Assignment::refused(e.to_string()),
        Ok(spec) => match table.holder(&spec) {
            Some(Tier::Emergency) => {
                Assignment::refused(format!("{spec} is one of kokeWM's emergency combinations"))
            }
            Some(Tier::Config) => Assignment::refused(format!(
                "{spec} is bound already, in [bindings] or by default"
            )),
            Some(Tier::Policy) | None => Assignment {
                keys: Some(Given {
                    spec,
                    consume: keys.consume,
                    configured: true,
                }),
                problem: None,
            },
        },
    };
    Some(assignment)
}

/// The keys the application of `shortcut` would like, if it may be given them: a key named
/// by its keysym, held with Super or with both Ctrl and Alt (what a program in front binds
/// for itself, a plain letter or Ctrl+Shift+C, is never taken from it), that `table` leaves
/// free.
fn liked(shortcut: &AskedShortcut, table: &BindingTable) -> Option<BindingSpec> {
    let keys = shortcut.preferred_trigger.as_deref()?;
    let spec = BindingSpec::parse(keys, table.mod_key()).ok()?;
    let Mods {
        ctrl, alt, logo, ..
    } = spec.mods;
    let named = matches!(spec.trigger, Trigger::Key(sym) if !is_ime_key(sym));
    (named && (logo || (ctrl && alt)) && table.holder(&spec).is_none()).then_some(spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ModContext, parse};
    use crate::input::binding::{Action, BindingFlags, ModKey, PolicyBindingId};

    fn config(text: &str) -> GlobalShortcutsConfig {
        parse(text).expect("a configuration").global_shortcuts
    }

    /// Mod+Return is the configuration's, Mod+D the policy's.
    fn table() -> BindingTable {
        let mut table = BindingTable::new(ModKey::Super);
        for (tier, keys, action) in [
            (Tier::Config, "Mod+Return", Action::Lock),
            (Tier::Policy, "Mod+D", Action::Policy(PolicyBindingId(1))),
        ] {
            table
                .declare(tier, keys, BindingFlags::default(), action)
                .expect("free keys");
        }
        table
    }

    fn asked(id: &str, preferred: &str) -> AskedShortcut {
        AskedShortcut {
            id: id.into(),
            description: String::new(),
            preferred_trigger: (!preferred.is_empty()).then(|| preferred.into()),
        }
    }

    /// The keys of `asked` (application, id, preferred keys) under the configuration `text`.
    fn keys(text: &str, asked_for: &[(&str, &str, &str)]) -> Vec<String> {
        let shortcuts: Vec<_> = asked_for
            .iter()
            .map(|(app, id, preferred)| (*app, asked(id, preferred)))
            .collect();
        let asked: Vec<_> = shortcuts.iter().map(|(app, s)| (*app, s)).collect();
        assign(&config(text), &table(), &asked)
            .iter()
            .map(Assignment::text)
            .collect()
    }

    /// The TOML examples of `text`: a document's blocks, or the settings of the template, that
    /// give shortcuts keys.
    fn examples(text: &str) -> Vec<String> {
        let mut examples = vec![String::new()];
        for line in text.lines() {
            let line = line.strip_prefix("##   ").unwrap_or(line).trim_start();
            if line.starts_with("```") || line.starts_with('#') {
                examples.push(String::new());
            } else {
                let example = examples.last_mut().expect("an example");
                example.push_str(line);
                example.push('\n');
            }
        }
        examples
            .retain(|e| e.starts_with("[global_shortcuts") || e.contains("\n[global_shortcuts."));
        examples
    }

    /// What the documents tell the user to write gives the shortcuts keys: nothing of
    /// kokeWM's own has them.
    #[test]
    fn the_documents_examples_are_keys_a_shortcut_gets() {
        for (name, text) in [
            (
                "the template",
                include_str!("../../../../../data/skel/config.toml"),
            ),
            (
                "daily-use.md",
                include_str!("../../../../../docs/daily-use.md"),
            ),
            (
                "ADR-037",
                include_str!("../../../../../docs/adr/0037-global-shortcuts-portal.md"),
            ),
        ] {
            let mut given = 0;
            for example in examples(text) {
                // The list's own output has headings too, but no settings.
                let Ok(config) = parse(&example) else {
                    assert!(example.contains(": no keys"), "{name}: {example}");
                    continue;
                };
                let table = config.bindings.table(ModContext::Tty).table;
                let shortcuts = config.global_shortcuts;
                for (app_id, id) in shortcuts.settings() {
                    let assignment = configured(&shortcuts, &table, app_id, id);
                    let assignment = assignment.expect("a setting");
                    assert_eq!(assignment.problem, None, "{name}: {id}");
                    given += usize::from(assignment.keys.is_some());
                }
            }
            assert!(given >= 2, "{name}: {given} keys");
        }
    }

    const AUTO: &str = "[global_shortcuts]\nauto_assign = true\n";

    #[test]
    fn the_user_gives_the_keys_and_nothing_is_given_unasked() {
        let text = "[global_shortcuts.app]\ntalk = 'F13'";
        assert_eq!(
            keys(
                text,
                &[
                    ("app", "talk", "CTRL+ALT+t"),
                    ("app", "mute", "CTRL+ALT+m"),
                    ("other", "talk", ""),
                ]
            ),
            ["F13", "", ""]
        );
    }

    #[test]
    fn keys_a_configured_binding_or_an_emergency_holds_are_refused_and_say_so() {
        let config = config(
            "[global_shortcuts.app]\na = 'Super+Return'\nb = 'Ctrl+Alt+F1'\nc = 'Mod+D'\n\
             d = 'none'",
        );
        let of = |id| configured(&config, &table(), "app", id).expect("configured");
        assert!(of("a").problem.is_some_and(|p| p.contains("[bindings]")));
        assert!(of("b").problem.is_some_and(|p| p.contains("emergency")));
        assert_eq!(
            of("c").text(),
            "Super+d",
            "the user's choice over the policy's"
        );
        assert_eq!(of("d"), Assignment::default());
        assert_eq!(configured(&config, &table(), "app", "e"), None);
    }

    #[test]
    fn with_auto_assign_a_free_and_safe_wish_is_granted() {
        let of = |preferred| keys(AUTO, &[("app", "id", preferred)]).remove(0);
        assert_eq!(of("CTRL+ALT+t"), "Ctrl+Alt+t");
        assert_eq!(of("LOGO+F9"), "Super+F9");
        for refused in [
            "",
            "t",
            "SHIFT+t",
            "F9",
            "CTRL+t",
            "CTRL+SHIFT+c",
            "ALT+F9",
            "LOGO+Return",
            "LOGO+d",
            "CTRL+ALT+F1",
            "CTRL+ALT+Muhenkan",
            "CTRL+ALT+code:30",
            "CTRL+ALT+Control_R",
            "HYPER+x",
            "nonsense",
        ] {
            assert_eq!(of(refused), "", "{refused}");
        }
    }

    #[test]
    fn a_wish_granted_once_is_not_granted_to_another_but_the_same_shortcut_keeps_it() {
        assert_eq!(
            keys(
                AUTO,
                &[
                    ("app", "talk", "CTRL+ALT+t"),
                    ("other", "talk", "CTRL+ALT+t"),
                    ("app", "talk", "CTRL+ALT+t"),
                ]
            ),
            ["Ctrl+Alt+t", "", "Ctrl+Alt+t"]
        );
    }

    #[test]
    fn the_users_keys_come_before_any_wish() {
        let text = format!("{AUTO}[global_shortcuts.late]\nx = 'Ctrl+Alt+t'\ny = 'none'\n");
        assert_eq!(
            keys(
                &text,
                &[
                    ("early", "talk", "CTRL+ALT+t"),
                    ("late", "x", ""),
                    ("late", "y", "CTRL+ALT+y"),
                ]
            ),
            ["", "Ctrl+Alt+t", ""]
        );
    }
}

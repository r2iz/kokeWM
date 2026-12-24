// SPDX-License-Identifier: GPL-3.0-or-later
//! What is taken of the shortcuts an application asks for: a bounded number of them, with
//! bounded strings that hold no control character (they reach the user's terminal, their
//! `config.toml` and the log). A shortcut that cannot be named so is left out, which the
//! portal allows: the application is told which ones are bound.

use std::collections::HashMap;

use zbus::zvariant::OwnedValue;

use super::AskedShortcut;

/// How many shortcuts a session binds at most.
pub(crate) const MAX_SHORTCUTS: usize = 128;
/// The longest id of a shortcut, in bytes.
pub(crate) const MAX_ID: usize = 256;
/// The longest description kept, in bytes; the rest is cut off.
pub(crate) const MAX_DESCRIPTION: usize = 256;
/// The longest preferred trigger read, in bytes.
pub(crate) const MAX_TRIGGER: usize = 128;
/// The longest application id, in bytes (D-Bus's own limit of a name).
pub(crate) const MAX_APP_ID: usize = 255;

/// The shortcuts taken of `asked`, in order: the first of each id.
pub(crate) fn shortcuts(asked: Vec<(String, HashMap<String, OwnedValue>)>) -> Vec<AskedShortcut> {
    let mut taken: Vec<AskedShortcut> = Vec::new();
    for (id, properties) in asked {
        if taken.len() == MAX_SHORTCUTS {
            break;
        }
        let nameable = !id.is_empty() && is_clean(&id, MAX_ID);
        if !nameable || taken.iter().any(|shortcut| shortcut.id == id) {
            continue;
        }
        let text = |key: &str| properties.get(key).and_then(|v| <&str>::try_from(v).ok());
        taken.push(AskedShortcut {
            description: description(text("description").unwrap_or_default()),
            preferred_trigger: text("preferred_trigger")
                .filter(|keys| !keys.is_empty() && is_clean(keys, MAX_TRIGGER))
                .map(str::to_owned),
            id,
        });
    }
    taken
}

/// Whether `app_id` can name an application (empty: the frontend cannot tell which).
pub(crate) fn is_app_id(app_id: &str) -> bool {
    is_clean(app_id, MAX_APP_ID)
}

/// Whether `text` is of at most `max` bytes without a control character.
fn is_clean(text: &str, max: usize) -> bool {
    text.len() <= max && !text.chars().any(char::is_control)
}

/// `text` on one line, its first [`MAX_DESCRIPTION`] bytes.
fn description(text: &str) -> String {
    let mut line = String::new();
    for c in text.chars() {
        let c = if c.is_control() { ' ' } else { c };
        if line.len() + c.len_utf8() > MAX_DESCRIPTION {
            break;
        }
        line.push(c);
    }
    line
}

#[cfg(test)]
mod tests {
    use zbus::zvariant::{OwnedValue, Str};

    use super::*;

    fn text(value: &str) -> OwnedValue {
        OwnedValue::from(Str::from(value.to_owned()))
    }

    fn asked(id: &str, properties: &[(&str, &str)]) -> (String, HashMap<String, OwnedValue>) {
        let properties = properties
            .iter()
            .map(|(key, value)| ((*key).to_owned(), text(value)))
            .collect();
        (id.to_owned(), properties)
    }

    #[test]
    fn a_shortcut_is_its_id_its_description_and_the_keys_it_would_like() {
        let taken = shortcuts(vec![
            asked(
                "talk",
                &[
                    ("description", "Push to talk"),
                    ("preferred_trigger", "CTRL+ALT+t"),
                    ("unknown", "ignored"),
                ],
            ),
            asked("mute", &[]),
        ]);
        assert_eq!(
            taken,
            [
                AskedShortcut {
                    id: "talk".into(),
                    description: "Push to talk".into(),
                    preferred_trigger: Some("CTRL+ALT+t".into()),
                },
                AskedShortcut {
                    id: "mute".into(),
                    description: String::new(),
                    preferred_trigger: None,
                },
            ]
        );
    }

    #[test]
    fn an_id_that_cannot_be_written_or_comes_twice_is_left_out() {
        let taken = shortcuts(vec![
            asked("", &[]),
            asked("a\nb", &[]),
            asked("\u{1b}[31m", &[]),
            asked(&"x".repeat(MAX_ID + 1), &[]),
            asked("same", &[("description", "first")]),
            asked("same", &[("description", "second")]),
            asked(&"x".repeat(MAX_ID), &[]),
        ]);
        let ids: Vec<_> = taken.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["same", "x".repeat(MAX_ID).as_str()]);
        assert_eq!(taken[0].description, "first");
    }

    #[test]
    fn a_description_is_one_line_cut_at_a_character() {
        let long = format!("a\tb\n{}", "あ".repeat(MAX_DESCRIPTION));
        let taken = shortcuts(vec![asked("id", &[("description", &long)])]);
        let kept = &taken[0].description;
        assert!(kept.starts_with("a b あ"), "{kept}");
        assert!(kept.len() <= MAX_DESCRIPTION && kept.len() > MAX_DESCRIPTION - 3);
    }

    #[test]
    fn a_property_of_another_type_and_keys_too_long_are_as_if_not_given() {
        let mut odd = asked(
            "odd",
            &[("preferred_trigger", &"x".repeat(MAX_TRIGGER + 1))],
        );
        odd.1.insert("description".into(), OwnedValue::from(7_u32));
        let taken = shortcuts(vec![odd, asked("nul", &[("preferred_trigger", "a\u{7}")])]);
        assert_eq!(taken[0].description, "");
        assert!(taken.iter().all(|s| s.preferred_trigger.is_none()));
    }

    #[test]
    fn the_shortcuts_past_the_limit_are_left_out() {
        let many = (0..MAX_SHORTCUTS + 5)
            .map(|n| asked(&n.to_string(), &[]))
            .collect();
        assert_eq!(shortcuts(many).len(), MAX_SHORTCUTS);
    }

    #[test]
    fn an_application_id_is_short_and_printable_or_empty() {
        assert!(is_app_id(""));
        assert!(is_app_id("com.example.App"));
        assert!(!is_app_id("com.example\n"));
        assert!(!is_app_id(&"a".repeat(MAX_APP_ID + 1)));
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The applications' global shortcuts (ADR-037).

use serde::{Deserialize, Serialize};

/// The payload of [`Request::ShortcutsList`](crate::Request::ShortcutsList): the global
/// shortcuts of the applications that asked for any since kokeWM started, and those the
/// configuration names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcuts {
    /// Whether kokeWM serves the portal the applications ask through.
    pub portal: bool,
    /// `[global_shortcuts] auto_assign`: a shortcut may be given the keys its application
    /// would like.
    pub auto_assign: bool,
    /// The applications, by their ids.
    pub apps: Vec<ShortcutApp>,
    /// How many shortcuts are not listed: an application asked for very many.
    #[serde(default)]
    pub left_out: usize,
}

/// An application and its global shortcuts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortcutApp {
    /// Its id, as the configuration names it (empty: the portal could not tell which
    /// application asked).
    pub app_id: String,
    /// It has its shortcuts bound now.
    pub connected: bool,
    /// Its shortcuts, in its order, then those only the configuration names.
    pub shortcuts: Vec<Shortcut>,
}

/// One global shortcut.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortcut {
    /// Its id, as the configuration names it.
    pub id: String,
    /// What the application says it does (empty if it said nothing).
    pub description: String,
    /// The application asked for it since kokeWM started. If not, only the configuration
    /// names it.
    pub asked: bool,
    /// The keys that set it off, if it has any.
    #[serde(default)]
    pub keys: Option<String>,
    /// The keys go to nothing else (false: the window with the focus gets them too).
    pub consume: bool,
    /// The keys were given by `auto_assign`, not by the user.
    pub auto: bool,
    /// The keys the application would like, as it wrote them.
    #[serde(default)]
    pub preferred: Option<String>,
    /// Why the keys the configuration gives cannot be used.
    #[serde(default)]
    pub problem: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_shortcut_is_read_from_its_documented_json() {
        let list = Shortcuts {
            portal: true,
            auto_assign: false,
            apps: vec![ShortcutApp {
                app_id: "org.example.Talk".into(),
                connected: true,
                shortcuts: vec![Shortcut {
                    id: "talk".into(),
                    description: "Push to talk".into(),
                    asked: true,
                    keys: Some("F13".into()),
                    ..Shortcut::default()
                }],
            }],
            left_out: 0,
        };
        let value = json!({
            "portal": true,
            "auto_assign": false,
            "apps": [{
                "app_id": "org.example.Talk",
                "connected": true,
                "shortcuts": [{
                    "id": "talk",
                    "description": "Push to talk",
                    "asked": true,
                    "keys": "F13",
                    "consume": false,
                    "auto": false,
                    "preferred": null,
                    "problem": null,
                }],
            }],
            "left_out": 0,
        });
        assert_eq!(serde_json::to_value(&list).unwrap(), value);
        assert_eq!(crate::reply::decode::<Shortcuts>(value).unwrap(), list);
    }
}

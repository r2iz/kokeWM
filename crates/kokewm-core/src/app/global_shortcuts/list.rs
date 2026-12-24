// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl shortcuts list`: the global shortcuts of every application that asked for any
//! this run, whether it still runs or not, and those only the configuration names (a wrong
//! id shows there).

use std::collections::BTreeMap;

use koke_dbus::shortcuts::{AskedShortcut, ShortcutsHandle};
use koke_ipc::reply;

use super::assign::{Assignment, configured};
use crate::app::State;

/// How many shortcuts of one application are listed at most: as many as a session binds, so
/// that an application's many sessions leave room for the others'.
const MAX_OF_APP: usize = 128;
/// How many shortcuts are listed at most, so that the answer always fits a line of the IPC.
const MAX_LISTED: usize = 512;

impl State {
    /// What `kokectl shortcuts list` shows.
    pub(in crate::app) fn global_shortcuts_list(&self) -> reply::Shortcuts {
        let config = &self.config().global_shortcuts;
        let registry = &self.global_shortcuts.registry;
        let given = |app_id: &str, id: &str| {
            configured(config, self.input.bindings(), app_id, id).unwrap_or_default()
        };
        let mut apps: BTreeMap<&str, reply::ShortcutApp> = BTreeMap::new();
        for session in registry.sessions() {
            let app = entry(&mut apps, &session.app_id);
            app.connected = true;
            for shortcut in &session.shortcuts {
                add(app, asked(&shortcut.asked, &shortcut.assignment));
            }
        }
        for known in registry.known() {
            let app = entry(&mut apps, &known.app_id);
            for shortcut in &known.shortcuts {
                add(app, asked(shortcut, &given(&known.app_id, &shortcut.id)));
            }
        }
        for (app_id, id) in config.settings() {
            let named = reply::Shortcut {
                id: id.to_owned(),
                ..with_keys(&given(app_id, id))
            };
            add(entry(&mut apps, app_id), named);
        }
        let mut apps: Vec<_> = apps.into_values().collect();
        let left_out = bound(&mut apps);
        let portal = self.global_shortcuts.portal.as_ref();
        reply::Shortcuts {
            portal: portal.is_some_and(ShortcutsHandle::is_served),
            auto_assign: config.auto_assign,
            apps,
            left_out,
        }
    }
}

/// Cuts `apps` to the bounds of the list; how many shortcuts went.
fn bound(apps: &mut [reply::ShortcutApp]) -> usize {
    let (mut room, mut left_out) = (MAX_LISTED, 0);
    for app in apps {
        let kept = app.shortcuts.len().min(MAX_OF_APP).min(room);
        left_out += app.shortcuts.len() - kept;
        room -= kept;
        app.shortcuts.truncate(kept);
    }
    left_out
}

fn entry<'a, 'k>(
    apps: &'a mut BTreeMap<&'k str, reply::ShortcutApp>,
    app_id: &'k str,
) -> &'a mut reply::ShortcutApp {
    apps.entry(app_id).or_insert_with(|| reply::ShortcutApp {
        app_id: app_id.to_owned(),
        connected: false,
        shortcuts: Vec::new(),
    })
}

/// Adds `shortcut` unless `app` has one of its id.
fn add(app: &mut reply::ShortcutApp, shortcut: reply::Shortcut) {
    if app.shortcuts.iter().all(|s| s.id != shortcut.id) {
        app.shortcuts.push(shortcut);
    }
}

fn asked(shortcut: &AskedShortcut, assignment: &Assignment) -> reply::Shortcut {
    reply::Shortcut {
        id: shortcut.id.clone(),
        description: shortcut.description.clone(),
        asked: true,
        preferred: shortcut.preferred_trigger.clone(),
        ..with_keys(assignment)
    }
}

fn with_keys(assignment: &Assignment) -> reply::Shortcut {
    let keys = assignment.keys.as_ref();
    reply::Shortcut {
        keys: keys.map(|given| given.spec.to_string()),
        consume: keys.is_some_and(|given| given.consume),
        auto: keys.is_some_and(|given| !given.configured),
        problem: assignment.problem.clone(),
        ..reply::Shortcut::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(shortcuts: usize) -> reply::ShortcutApp {
        let shortcut = |n: usize| reply::Shortcut {
            id: n.to_string(),
            ..reply::Shortcut::default()
        };
        reply::ShortcutApp {
            app_id: "app".into(),
            connected: true,
            shortcuts: (0..shortcuts).map(shortcut).collect(),
        }
    }

    #[test]
    fn one_application_does_not_crowd_the_others_out_of_the_list() {
        let mut apps = vec![app(MAX_OF_APP + 7), app(3)];
        assert_eq!(bound(&mut apps), 7);
        let listed: Vec<_> = apps.iter().map(|app| app.shortcuts.len()).collect();
        assert_eq!(listed, [MAX_OF_APP, 3]);
    }

    #[test]
    fn the_whole_list_is_bounded() {
        let mut apps = vec![app(MAX_OF_APP); 5];
        assert_eq!(bound(&mut apps), 5 * MAX_OF_APP - MAX_LISTED);
        assert_eq!(apps[4].shortcuts, []);
    }

    /// The longest strings of the longest list, each character escaped, fit the IPC's line.
    #[test]
    fn the_longest_list_fits_a_line_of_the_ipc() {
        let long = |bytes: usize| "\"".repeat(bytes);
        let shortcut = reply::Shortcut {
            id: long(256),
            description: long(256),
            asked: true,
            keys: None,
            preferred: Some(long(128)),
            problem: Some(long(128)),
            ..reply::Shortcut::default()
        };
        let app = reply::ShortcutApp {
            app_id: long(255),
            connected: true,
            shortcuts: vec![shortcut; MAX_LISTED],
        };
        let line = serde_json::to_string(&app).expect("JSON");
        assert!(line.len() < koke_ipc::MAX_LINE, "{}", line.len());
    }
}

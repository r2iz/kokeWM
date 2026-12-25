// SPDX-License-Identifier: GPL-3.0-or-later
//! `kokectl shortcuts list`: the global shortcuts of every application that asked for any
//! this run, whether it still runs or not, and those only the configuration names (a wrong
//! id shows there).

use std::collections::{BTreeMap, HashSet};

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
        let mut apps: BTreeMap<&str, Listed<'_>> = BTreeMap::new();
        for session in registry.sessions() {
            let app = entry(&mut apps, &session.app_id);
            app.reply.connected = true;
            for shortcut in &session.shortcuts {
                app.add(&shortcut.asked.id, || {
                    asked(&shortcut.asked, &shortcut.assignment)
                });
            }
        }
        for known in registry.known() {
            let app = entry(&mut apps, &known.app_id);
            for shortcut in &known.shortcuts {
                app.add(&shortcut.id, || {
                    asked(shortcut, &given(&known.app_id, &shortcut.id))
                });
            }
        }
        for (app_id, id) in config.settings() {
            entry(&mut apps, app_id).add(id, || reply::Shortcut {
                id: id.to_owned(),
                ..with_keys(&given(app_id, id))
            });
        }
        let (apps, left_out) = bounded(apps.into_values());
        let portal = self.global_shortcuts.portal.as_ref();
        reply::Shortcuts {
            portal: portal.is_some_and(ShortcutsHandle::is_served),
            auto_assign: config.auto_assign,
            apps,
            left_out,
        }
    }
}

/// An application's part of the list.
struct Listed<'a> {
    reply: reply::ShortcutApp,
    /// The ids of its shortcuts, those left out too.
    ids: HashSet<&'a str>,
}

impl<'a> Listed<'a> {
    fn new(app_id: &str) -> Self {
        Self {
            reply: reply::ShortcutApp {
                app_id: app_id.to_owned(),
                connected: false,
                shortcuts: Vec::new(),
            },
            ids: HashSet::new(),
        }
    }

    /// Lists the shortcut `id`, unless it is or there are too many.
    fn add(&mut self, id: &'a str, shortcut: impl FnOnce() -> reply::Shortcut) {
        if self.ids.insert(id) && self.reply.shortcuts.len() < MAX_OF_APP {
            self.reply.shortcuts.push(shortcut());
        }
    }
}

fn entry<'a, 'k>(
    apps: &'a mut BTreeMap<&'k str, Listed<'k>>,
    app_id: &'k str,
) -> &'a mut Listed<'k> {
    apps.entry(app_id).or_insert_with(|| Listed::new(app_id))
}

/// The list of `apps` within its bound; how many shortcuts are left out.
fn bounded<'a>(apps: impl Iterator<Item = Listed<'a>>) -> (Vec<reply::ShortcutApp>, usize) {
    let (mut room, mut left_out) = (MAX_LISTED, 0);
    let apps = apps
        .map(|Listed { mut reply, ids }| {
            reply.shortcuts.truncate(room);
            room -= reply.shortcuts.len();
            left_out += ids.len() - reply.shortcuts.len();
            reply
        })
        .collect();
    (apps, left_out)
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

    /// The shortcuts listed of each of `apps` (how many ids each has), and those left out.
    fn listed(apps: &[usize]) -> (Vec<usize>, usize) {
        let ids: Vec<_> = (0..1000).map(|n| n.to_string()).collect();
        let apps = apps.iter().map(|&count| {
            let mut app = Listed::new("app");
            for id in ids[..count].iter().chain(&ids[..1]) {
                app.add(id, reply::Shortcut::default);
            }
            app
        });
        let (apps, left_out) = bounded(apps);
        (apps.iter().map(|a| a.shortcuts.len()).collect(), left_out)
    }

    #[test]
    fn one_application_does_not_crowd_the_others_out_of_the_list() {
        assert_eq!(listed(&[MAX_OF_APP + 7, 3]), (vec![MAX_OF_APP, 3], 7));
    }

    #[test]
    fn the_whole_list_is_bounded() {
        let (apps, left_out) = listed(&[MAX_OF_APP; 5]);
        assert_eq!(apps.iter().sum::<usize>(), MAX_LISTED);
        assert_eq!(left_out, 5 * MAX_OF_APP - MAX_LISTED);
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

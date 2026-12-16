// SPDX-License-Identifier: GPL-3.0-or-later
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use super::files::{ini_entries, read_ini};

#[derive(Default)]
pub(super) struct DesktopIndex {
    ids: HashMap<String, Arc<str>>,
    folded_ids: HashMap<String, Arc<str>>,
    classes: HashMap<String, Arc<str>>,
    folded_classes: HashMap<String, Arc<str>>,
}

impl DesktopIndex {
    pub(super) fn scan(roots: &[PathBuf]) -> Self {
        let mut index = Self::default();
        let mut seen = HashSet::new();
        for root in roots {
            let mut dirs = VecDeque::from([(root.clone(), String::new())]);
            while let Some((path, prefix)) = dirs.pop_front() {
                let Ok(entries) = fs::read_dir(path) else {
                    continue;
                };
                let mut entries: Vec<_> = entries.flatten().collect();
                entries.sort_by_cached_key(fs::DirEntry::file_name);
                for entry in entries {
                    let name = entry.file_name();
                    let Some(name) = name.to_str() else { continue };
                    if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                        dirs.push_back((entry.path(), format!("{prefix}{name}-")));
                    } else if let Some(stem) = name
                        .strip_suffix(".desktop")
                        .filter(|stem| !stem.is_empty())
                    {
                        let id = format!("{prefix}{stem}");
                        if !seen.contains(&id)
                            && let Some(entry) =
                                read_ini(&entry.path()).and_then(|text| DesktopEntry::parse(&text))
                        {
                            seen.insert(id.clone());
                            index.insert(id, entry);
                        }
                    }
                }
            }
        }
        index
    }

    fn insert(&mut self, id: String, entry: DesktopEntry) {
        if entry.hidden {
            return;
        }
        let Some(icon) = entry.icon else { return };
        let icon: Arc<str> = icon.into();
        self.folded_ids
            .entry(id.to_ascii_lowercase())
            .or_insert_with(|| icon.clone());
        self.ids.insert(id, icon.clone());
        if let Some(class) = entry.startup_class {
            self.folded_classes
                .entry(class.to_ascii_lowercase())
                .or_insert_with(|| icon.clone());
            self.classes.entry(class).or_insert(icon);
        }
    }

    pub(super) fn icon(&self, app_id: &str) -> Option<&str> {
        let folded = app_id.to_ascii_lowercase();
        self.ids
            .get(app_id)
            .or_else(|| self.folded_ids.get(&folded))
            .or_else(|| self.classes.get(app_id))
            .or_else(|| self.folded_classes.get(&folded))
            .map(Arc::as_ref)
    }
}

#[derive(Default)]
struct DesktopEntry {
    icon: Option<String>,
    startup_class: Option<String>,
    hidden: bool,
}

impl DesktopEntry {
    fn parse(text: &str) -> Option<Self> {
        let mut entries = ini_entries(text)
            .filter(|(group, _, _)| *group == "Desktop Entry")
            .peekable();
        entries.peek()?;
        let mut entry = Self::default();
        for (_, key, value) in entries {
            match key {
                "Icon" => entry.icon = unescape(value),
                "StartupWMClass" => entry.startup_class = unescape(value),
                "Hidden" => entry.hidden = value == "true",
                _ => {}
            }
        }
        Some(entry)
    }
}

fn unescape(value: &str) -> Option<String> {
    let mut chars = value.chars();
    let mut result = String::with_capacity(value.len());
    while let Some(c) = chars.next() {
        result.push(match c {
            '\\' => match chars.next()? {
                's' => ' ',
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                '\\' => '\\',
                _ => return None,
            },
            '\0' => return None,
            c => c,
        });
    }
    (!result.is_empty()).then_some(result)
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! The table of config symbols (m7-plan 12 の 9 (b)).

use std::collections::BTreeSet;

use super::{ConfigKind, SYMBOLS, kind_of};
use crate::check::MAX_NAME;

const SKEL: &str = include_str!("../../../../data/skel/config.toml");

#[test]
fn a_known_path_has_its_kind_and_another_none() {
    assert_eq!(kind_of("animations.open"), Some(ConfigKind::Animation));
    assert_eq!(
        kind_of("animations.open.duration_ms"),
        Some(ConfigKind::Number)
    );
    assert_eq!(kind_of("effects.wobbly.enabled"), Some(ConfigKind::Bool));
    assert_eq!(kind_of("effects.cube.background"), Some(ConfigKind::Colour));
    assert_eq!(kind_of("animations.startup"), None);
    assert_eq!(kind_of("animations"), None);
    assert_eq!(kind_of(""), None);
}

#[test]
fn every_path_is_once_in_the_table_and_short_enough_to_name() {
    let mut seen = BTreeSet::new();
    for symbol in SYMBOLS {
        assert!(seen.insert(symbol.path), "{} twice", symbol.path);
        assert!(symbol.path.len() <= MAX_NAME, "{}", symbol.path);
    }
}

/// The keys of the skeleton's config.toml (every line commented out): `section.key` for each
/// `key =` under `[section]`, and `section.key.inner` for each key of an inline table.
fn skel_keys() -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let mut section = String::new();
    for line in SKEL.lines() {
        let Some(line) = line.strip_prefix('#') else {
            continue;
        };
        if line.starts_with('#') {
            continue;
        }
        if let Some(header) = line.strip_prefix('[') {
            section = header.trim_end_matches(']').to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once(" = ") else {
            continue;
        };
        let key = format!("{section}.{key}");
        if let Some(inline) = value.trim().strip_prefix('{') {
            for part in inline.trim_end_matches('}').split(',') {
                if let Some((inner, _)) = part.split_once('=') {
                    keys.insert(format!("{key}.{}", inner.trim()));
                }
            }
        }
        keys.insert(key);
    }
    keys
}

/// Every path names a key of config.toml as the skeleton documents it (kokeWM resolves the
/// values; config::animations and config::effects read them).
#[test]
fn every_path_is_a_key_of_the_documented_config() {
    let keys = skel_keys();
    assert!(keys.contains("animations.open"), "{keys:?}");
    for symbol in SYMBOLS {
        assert!(
            keys.contains(symbol.path),
            "{} is no key of config.toml",
            symbol.path
        );
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later
//! Patterns of names, for the parts of the configuration that choose by one.

use serde::Deserialize;

/// A pattern of a whole name: `*` stands for any run of characters (none too), every other
/// character for itself (case matters). `"mpv"` is that app_id alone, `"*Steam*"` any title
/// with `Steam` in it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[cfg_attr(test, derive(schemars::JsonSchema), schemars(inline))]
#[serde(transparent)]
pub(crate) struct NamePattern(String);

impl NamePattern {
    pub(crate) fn new(pattern: impl Into<String>) -> Self {
        Self(pattern.into())
    }

    pub(super) fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `name` is matched whole.
    pub(crate) fn matches(&self, name: &str) -> bool {
        let mut parts = self.0.split('*');
        let first = parts.next().unwrap_or("");
        let Some(mut rest) = name.strip_prefix(first) else {
            return false;
        };
        let parts: Vec<&str> = parts.collect();
        let Some((last, middle)) = parts.split_last() else {
            return rest.is_empty();
        };
        for part in middle {
            match rest.find(part) {
                Some(i) => rest = &rest[i + part.len()..],
                None => return false,
            }
        }
        rest.len() >= last.len() && rest.ends_with(last)
    }
}

/// The check of a string that a pattern is made of.
pub(super) fn no_nul(pattern: &str, _: &()) -> garde::Result {
    if pattern.contains('\0') {
        return Err(garde::Error::new("a NUL character cannot be used"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::NamePattern;

    /// A pattern matches a whole name; `*` any run of characters.
    #[test]
    fn a_name_pattern_matches_whole_names() {
        let table = [
            ("mpv", "mpv", true),
            ("mpv", "mpv2", false),
            ("mpv", "xmpv", false),
            ("mpv", "MPV", false),
            ("*", "", true),
            ("*", "anything", true),
            ("steam_app_*", "steam_app_42", true),
            ("steam_app_*", "steam_app_", true),
            ("steam_app_*", "steam_ap", false),
            ("*Steam*", "Steam", true),
            ("*Steam*", "the Steam game", true),
            ("*Steam*", "steam", false),
            ("a*b*c", "abc", true),
            ("a*b*c", "a-b-b-c", true),
            ("a*b*c", "a-c-b", false),
            ("a*a", "a", false),
            ("a*a", "aa", true),
        ];
        for (pattern, name, matches) in table {
            assert_eq!(
                NamePattern::new(pattern).matches(name),
                matches,
                "{pattern:?} against {name:?}"
            );
        }
    }
}

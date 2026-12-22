// SPDX-License-Identifier: GPL-3.0-or-later
//! The name an agent gives itself. Nobody checks it, so it is only ever shown beside the
//! connection's number, and never logged.
use std::fmt;

use unicode_general_category::{GeneralCategory, get_general_category};

const LONGEST: usize = 24;
/// Enough for every script; more of them pile up over the lines around the name.
const MARKS_IN_A_ROW: usize = 2;

/// A name that shows as it was given: nothing in it is invisible or reorders its surroundings.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct AgentName(Box<str>);

impl AgentName {
    /// `text` without the space around it and with one between its words.
    pub(crate) fn parse(text: &str) -> Result<Self, &'static str> {
        let text = text.trim();
        if text.chars().any(is_hidden) {
            return Err("name has a control or invisible character");
        }
        let name = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !(1..=LONGEST).contains(&name.chars().count()) {
            return Err("name is not 1 to 24 characters");
        }
        if !name.chars().any(char::is_alphanumeric) {
            return Err("name has no letter or digit");
        }
        let mut marks = 0;
        for c in name.chars() {
            marks = if is_mark(c) { marks + 1 } else { 0 };
            if marks > MARKS_IN_A_ROW {
                return Err("name has too many combining marks in a row");
            }
        }
        Ok(Self(name.into()))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AgentName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("AgentName(..)")
    }
}

/// Whether `c` draws nothing or changes how its neighbors are ordered.
fn is_hidden(c: char) -> bool {
    matches!(
        get_general_category(c),
        GeneralCategory::Control
            | GeneralCategory::Format
            | GeneralCategory::LineSeparator
            | GeneralCategory::ParagraphSeparator
    ) || matches!(
        c,
        // Fillers: letters, marks and symbols by their category.
        '\u{34F}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180B}'..='\u{180F}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{FFA0}'
            // Reserved for characters that draw nothing.
            | '\u{2065}'
            | '\u{FFF0}'..='\u{FFF8}'
            | '\u{E0000}'..='\u{E00FF}'
            | '\u{E01F0}'..='\u{E0FFF}'
    )
}

fn is_mark(c: char) -> bool {
    matches!(
        get_general_category(c),
        GeneralCategory::NonspacingMark
            | GeneralCategory::SpacingMark
            | GeneralCategory::EnclosingMark
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(text: &str) -> Option<String> {
        Some(AgentName::parse(text).ok()?.as_str().to_owned())
    }

    #[test]
    fn a_name_is_trimmed_and_its_words_are_one_space_apart() {
        for (text, name) in [
            ("Claude", "Claude"),
            ("  Claude \n", "Claude"),
            ("Claude \u{3000}\u{A0} Code", "Claude Code"),
            ("調査担当", "調査担当"),
            ("عميل البحث", "عميل البحث"),
            ("7", "7"),
            ("🤖 Codex", "🤖 Codex"),
            ("ผู้ช่วย", "ผู้ช่วย"),
        ] {
            assert_eq!(parsed(text).as_deref(), Some(name), "{text:?}");
        }
    }

    #[test]
    fn a_name_has_1_to_24_characters_once_trimmed() {
        assert_eq!(parsed(""), None);
        assert_eq!(parsed(" \t\u{3000}"), None);
        let longest = "骨".repeat(24);
        assert_eq!(parsed(&format!(" {longest} ")), Some(longest.clone()));
        assert_eq!(parsed(&format!("{longest}骨")), None);
        assert!(parsed(&format!("{}   {}", "a".repeat(12), "b".repeat(11))).is_some());
    }

    #[test]
    fn a_name_has_a_letter_or_a_digit() {
        for text in ["#", "- -", "🤖", "\u{301}", "\u{3164}"] {
            assert_eq!(parsed(text), None, "{text:?}");
        }
    }

    #[test]
    fn nothing_in_a_name_hides_breaks_the_line_or_reorders() {
        for c in [
            '\0',
            '\t',
            '\n',
            '\r',
            '\u{1B}',
            '\u{7F}',
            '\u{85}',
            '\u{AD}',
            '\u{34F}',
            '\u{61C}',
            '\u{115F}',
            '\u{180E}',
            '\u{200B}',
            '\u{200D}',
            '\u{200F}',
            '\u{2028}',
            '\u{2029}',
            '\u{202E}',
            '\u{2060}',
            '\u{2066}',
            '\u{2069}',
            '\u{2800}',
            '\u{3164}',
            '\u{FEFF}',
            '\u{FFA0}',
            '\u{FFF9}',
            '\u{E0041}',
        ] {
            assert_eq!(parsed(&format!("a{c}b")), None, "{c:?}");
        }
    }

    #[test]
    fn at_most_two_combining_marks_follow_each_other() {
        assert!(parsed("a\u{301}\u{302}b\u{301}\u{302}").is_some());
        assert_eq!(parsed("a\u{301}\u{302}\u{303}"), None);
        assert_eq!(parsed("a\u{301}\u{20DD}\u{93E}"), None);
        assert!(parsed("☁\u{FE0F} Claude").is_some());
    }

    #[test]
    fn a_name_is_not_in_what_is_logged() {
        let name = AgentName::parse("Claude").unwrap();
        assert_eq!(format!("{name:?}"), "AgentName(..)");
    }
}

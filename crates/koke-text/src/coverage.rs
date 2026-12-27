// SPDX-License-Identifier: GPL-3.0-or-later
//! What a font needs to set a text: its characters as a reader sees them (grapheme clusters),
//! and which code points of each take a glyph.

use std::ops::Range;

use swash::text::Codepoint;
use unicode_segmentation::UnicodeSegmentation;

/// A character as a reader sees it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Character {
    pub(crate) bytes: Range<usize>,
    /// Its code points that take a glyph, composed where Unicode has them so. The others
    /// (selectors, joiners, controls) ask nothing of a font: one that has only those has
    /// nothing of the character.
    visible: Vec<char>,
}

/// The characters of `text`, in order: where cosmic-text reads which face sets what follows, so
/// a face chosen for less than one of them would set none of it, or all.
pub(crate) fn characters(text: &str) -> Vec<Character> {
    (text.grapheme_indices(true))
        .map(|(at, grapheme)| {
            let mut visible: Vec<char> = Vec::new();
            for c in (grapheme.chars()).filter(|&c| !c.is_control() && !is_ignorable(c)) {
                match visible.last_mut() {
                    Some(last) if let Some(both) = char::compose(*last, c) => *last = both,
                    _ => visible.push(c),
                }
            }
            Character {
                bytes: at..at + grapheme.len(),
                visible,
            }
        })
        .collect()
}

/// Unicode 17.0's `Default_Ignorable_Code_Point`: a font without them shows nothing in
/// their place.
fn is_ignorable(c: char) -> bool {
    matches!(c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}'..='\u{1160}' | '\u{17B4}'..='\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{3164}' | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}'
        | '\u{FFA0}' | '\u{FFF0}'..='\u{FFF8}' | '\u{1BCA0}'..='\u{1BCA3}'
        | '\u{1D173}'..='\u{1D17A}' | '\u{E0000}'..='\u{E0FFF}')
}

impl Character {
    /// How many glyphs it needs at the least.
    pub(crate) fn needs(&self) -> usize {
        self.visible.len()
    }

    /// How many of them a font has that `has` these code points, composed or apart.
    pub(crate) fn covered(&self, has: impl Fn(char) -> bool) -> usize {
        (self.visible.iter())
            .filter(|&&c| has(c) || c.decompose().all(&has))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one character of `text`: what a font of the code points `font` has of it, and
    /// what it needs.
    fn covered(text: &str, font: &str) -> (usize, usize) {
        let characters = characters(text);
        assert_eq!(characters.len(), 1, "{text:?}");
        let covered = characters[0].covered(|c| font.contains(c));
        (covered, characters[0].needs())
    }

    /// Noto Sans has the selectors and the joiners, and no kanji.
    #[test]
    fn a_font_of_the_invisible_code_points_alone_has_nothing_of_a_character() {
        for invisible in [
            '\u{FE00}',
            '\u{E0100}',
            '\u{200D}',
            '\u{200C}',
            '\u{34F}',
            '\u{FE0E}',
        ] {
            let text = format!("端{invisible}");
            assert_eq!(covered(&text, &invisible.to_string()), (0, 1), "{text:?}");
            assert_eq!(covered(&text, "端"), (1, 1), "{text:?}");
        }
        for text in ["\u{200B}", "\t", "\u{1}", "\u{2066}", "\u{FEFF}"] {
            assert_eq!(covered(text, ""), (0, 0), "{text:?}");
        }
    }

    /// A font may have a character composed or in parts, however the text is written.
    #[test]
    fn a_character_is_covered_composed_or_in_parts() {
        for text in ["が", "か\u{3099}"] {
            assert_eq!(covered(text, "が"), (1, 1), "{text}");
            assert_eq!(covered(text, "か\u{3099}"), (1, 1), "{text}");
            assert_eq!(covered(text, "か"), (0, 1), "{text}");
        }
        assert_eq!(covered("\u{1112}\u{1161}\u{11AB}", "한"), (1, 1));
        assert_eq!(covered("한", "\u{1112}\u{1161}\u{11AB}"), (1, 1));
        assert_eq!(covered("ấ", "a\u{302}\u{301}"), (1, 1));
        assert_eq!(covered("k\u{3099}", "k"), (1, 2), "no composed form");
    }

    /// The characters of `text`, as text.
    fn split(text: &str) -> Vec<&str> {
        (characters(text).into_iter())
            .map(|character| &text[character.bytes])
            .collect()
    }

    #[test]
    fn a_text_is_split_by_its_graphemes() {
        for characters in [
            &["a", "b\u{301}", "か\u{3099}", "端"][..],
            &["端\u{E0100}", "端\u{FE00}", "端"],
            &["👩\u{200D}💻", "👨\u{200D}👩\u{200D}👧", "☝🏽", "🇯🇵", "🇫🇷"],
            &["1\u{FE0F}\u{20E3}", "♥\u{FE0F}", "♥\u{FE0E}"],
            &["\u{1112}\u{1161}\u{11AB}", "한"],
            &[],
        ] {
            assert_eq!(split(&characters.concat()), characters);
        }
    }

    /// cosmic-text reads a text's face where such a character begins, and nowhere in it.
    #[test]
    fn the_letters_of_a_syllable_are_one_character() {
        for characters in [
            &["क\u{94D}ष", "क\u{94D}ष\u{93F}", "न\u{940}"][..],
            &["ก\u{E47}", "ก\u{E33}", "เ", "ก"],
        ] {
            assert_eq!(split(&characters.concat()), characters);
        }
    }
}

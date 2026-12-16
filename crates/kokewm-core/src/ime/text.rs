// SPDX-License-Identifier: GPL-3.0-or-later
//! The text that text-input-v3 and input-method-v2 carry, checked against their rules:
//! UTF-8 (the types guarantee it), at most [`MAX_TEXT_BYTES`] bytes, and offsets that are
//! byte offsets on character boundaries. The relay passes on only checked text, so no event
//! it makes is longer than a Wayland message may be.
//!
//! What is typed never reaches a log (m2-plan 3.40): [`Text`]'s `Debug` shows its length
//! only.

use std::fmt;

/// The most bytes one string may have in either protocol.
pub(crate) const MAX_TEXT_BYTES: usize = 4000;

/// Why text from a client was refused.
#[derive(Copy, Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum TextError {
    #[error("{bytes} bytes of text is over the protocols' limit of {MAX_TEXT_BYTES}")]
    TooLong { bytes: usize },
    #[error("offset {offset} is outside the text or inside a character")]
    BadOffset { offset: i32 },
}

/// A string within [`MAX_TEXT_BYTES`].
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Text(String);

impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Text({} bytes)", self.0.len())
    }
}

impl Text {
    pub(crate) fn new(text: String) -> Result<Self, TextError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(TextError::TooLong { bytes: text.len() });
        }
        Ok(Self(text))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `offset` as an index of this text: inside it (or at its end) and on a character
    /// boundary.
    fn index(&self, offset: i32) -> Result<u32, TextError> {
        usize::try_from(offset)
            .ok()
            .filter(|&at| self.0.is_char_boundary(at))
            .and_then(|at| u32::try_from(at).ok())
            .ok_or(TextError::BadOffset { offset })
    }
}

/// The text around the cursor of a text input, without its preedit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurroundingText {
    text: Text,
    cursor: u32,
    anchor: u32,
}

impl SurroundingText {
    /// `cursor` and `anchor` (the other end of the selection; the cursor without one) are
    /// byte offsets into `text`.
    pub(crate) fn new(text: String, cursor: i32, anchor: i32) -> Result<Self, TextError> {
        let text = Text::new(text)?;
        let cursor = text.index(cursor)?;
        let anchor = text.index(anchor)?;
        Ok(Self {
            text,
            cursor,
            anchor,
        })
    }

    pub(crate) fn text(&self) -> &str {
        self.text.as_str()
    }

    pub(crate) fn cursor(&self) -> u32 {
        self.cursor
    }

    pub(crate) fn anchor(&self) -> u32 {
        self.anchor
    }
}

/// Text being composed, shown at the cursor of a text input until it is committed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Preedit {
    text: Text,
    cursor_begin: i32,
    cursor_end: i32,
}

impl Preedit {
    /// The cursor spans `cursor_begin..cursor_end` (byte offsets into `text`), or is hidden
    /// when both are -1.
    pub(crate) fn new(text: String, cursor_begin: i32, cursor_end: i32) -> Result<Self, TextError> {
        let text = Text::new(text)?;
        if (cursor_begin, cursor_end) != (-1, -1) {
            text.index(cursor_begin)?;
            text.index(cursor_end)?;
        }
        Ok(Self {
            text,
            cursor_begin,
            cursor_end,
        })
    }

    pub(crate) fn text(&self) -> &str {
        self.text.as_str()
    }

    pub(crate) fn cursor_begin(&self) -> i32 {
        self.cursor_begin
    }

    pub(crate) fn cursor_end(&self) -> i32 {
        self.cursor_end
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{MAX_TEXT_BYTES, Preedit, SurroundingText, Text, TextError};

    #[test]
    fn text_may_have_4000_bytes_and_no_more() {
        assert!(Text::new("a".repeat(MAX_TEXT_BYTES)).is_ok());
        assert_eq!(
            Text::new("a".repeat(MAX_TEXT_BYTES + 1)),
            Err(TextError::TooLong { bytes: 4001 })
        );
        // 1334 three-byte characters are 4002 bytes, though only 1334 characters.
        assert_eq!(
            Text::new("あ".repeat(1334)),
            Err(TextError::TooLong { bytes: 4002 })
        );
    }

    #[test]
    fn surrounding_offsets_are_byte_offsets_on_character_boundaries() {
        let ok = SurroundingText::new("日本語".into(), 3, 9).expect("boundaries");
        assert_eq!((ok.text(), ok.cursor(), ok.anchor()), ("日本語", 3, 9));
        assert_eq!(
            SurroundingText::new("日本語".into(), 1, 1),
            Err(TextError::BadOffset { offset: 1 })
        );
        assert_eq!(
            SurroundingText::new("日本語".into(), 0, 10),
            Err(TextError::BadOffset { offset: 10 })
        );
        assert_eq!(
            SurroundingText::new("abc".into(), -1, 0),
            Err(TextError::BadOffset { offset: -1 })
        );
    }

    #[test]
    fn debug_shows_how_long_text_is_and_not_what_it_says() {
        let typed = Preedit::new("ひみつ".into(), 0, 9).expect("valid");
        let shown = format!("{typed:?}");
        assert!(shown.contains("Text(9 bytes)"), "{shown}");
        assert!(!shown.contains("ひみつ"), "{shown}");
    }

    #[test]
    fn a_preedit_cursor_is_hidden_or_on_boundaries() {
        assert!(Preedit::new("かな".into(), -1, -1).is_ok());
        let ok = Preedit::new("かな".into(), 0, 6).expect("boundaries");
        assert_eq!(
            (ok.text(), ok.cursor_begin(), ok.cursor_end()),
            ("かな", 0, 6)
        );
        assert_eq!(
            Preedit::new("かな".into(), 0, 2),
            Err(TextError::BadOffset { offset: 2 })
        );
        assert_eq!(
            Preedit::new("か".repeat(1334), 0, 0),
            Err(TextError::TooLong { bytes: 4002 })
        );
    }
}

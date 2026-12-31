// SPDX-License-Identifier: GPL-3.0-or-later
//! Asking for the faces of a style: the question, its answer and who answers it. The
//! desktop's font configuration is the caller's to read (a [`FontMatcher`]); this crate sets
//! text by its answers (ADR-031 decision 20).

use std::fmt::Debug;
use std::path::PathBuf;

/// What a text is to be set in: families in preference order, a weight and a language.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontQuery {
    /// The families, the first preferred; a generic one by its name in fontconfig
    /// (`sans-serif`, `serif`, `monospace`, `emoji`).
    pub families: Vec<String>,
    /// The weight, 100..=900 (OpenType's scale).
    pub weight: u16,
    /// The language as a BCP 47 tag (`ja-JP`).
    pub language: String,
}

/// A face of a font file.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FontFace {
    /// The file.
    pub path: PathBuf,
    /// The face within the file (0 unless it is a collection).
    pub index: u32,
    /// The weight it is set at (OpenType's scale): a variable font's axis takes it.
    pub weight: u16,
}

/// Names the faces of a style, as the desktop's font configuration orders them.
pub trait FontMatcher: Send + Sync + Debug {
    /// The faces for `query`, the best first: each character of a text is set in the first
    /// that has it. Slow work is fine: it is asked off the main loop, on the thread of the
    /// [`Typesetter`](crate::Typesetter), once for each query until the fonts load again,
    /// and for a limited number of them.
    fn faces(&self, query: &FontQuery) -> Result<Vec<FontFace>, MatchError>;
}

/// Why a [`FontMatcher`] named no faces.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct MatchError(Box<dyn std::error::Error + Send + Sync>);

impl MatchError {
    /// The error for `cause`.
    pub fn new(cause: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self(cause.into())
    }
}

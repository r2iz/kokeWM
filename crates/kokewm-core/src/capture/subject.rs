// SPDX-License-Identifier: GPL-3.0-or-later
//! What a picture shows, as the rules of `[[capture.hide]]` know it (ADR-045 decision 5). A
//! picture outlives what it was taken of, and the rules may change after: it keeps the names,
//! which the rules of the moment are read against, not only what they said then.

use std::sync::Arc;

use super::HideFrom;

/// What a client calls one of its windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Names {
    pub(crate) app_id: String,
    pub(crate) title: String,
    lost: bool,
}

impl Names {
    pub(crate) fn new(app_id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            title: title.into(),
            lost: false,
        }
    }

    /// Names that were not kept: any rule for windows may be for them.
    pub(crate) fn lost() -> Self {
        Self {
            lost: true,
            ..Self::new("", "")
        }
    }

    pub(crate) fn are_lost(&self) -> bool {
        self.lost
    }
}

/// Names shared by everything that was made under them.
pub(crate) type SharedNames = Arc<[Arc<Names>]>;

/// The names that count for a text of a window's decoration as a frame draws it: it follows
/// the window's title later than the rules do.
#[derive(Clone, Debug)]
pub(crate) struct TextUnder {
    /// Those its decoration was made under.
    pub(crate) made: SharedNames,
    /// Those of the text drawn in its place until its own is up.
    pub(crate) former: Option<SharedNames>,
}

impl TextUnder {
    /// Each of the names.
    pub(crate) fn names(&self) -> impl Iterator<Item = &Arc<Names>> {
        self.made
            .iter()
            .chain(self.former.iter().flat_map(|f| f.iter()))
    }
}

/// What is shown, by all it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    /// A window: each of the names that count for its contents.
    Window(Vec<Arc<Names>>),
    /// A layer-shell surface, by its namespace.
    Panel(String),
}

/// What a picture that is drawn on by itself (a drag's icon, a closed window's or panel's ghost,
/// a crossfade's old contents) was taken of.
#[derive(Clone, Debug)]
pub(crate) struct PictureOf {
    pub(crate) subject: Subject,
    /// From whom it was hidden as the picture was taken: at least from them it is until the
    /// picture goes.
    pub(crate) hidden: Option<HideFrom>,
}

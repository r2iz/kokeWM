// SPDX-License-Identifier: GPL-3.0-or-later
//! What a picture shows, as the rules of `[[capture.hide]]` know it (ADR-045 decision 5). A
//! picture outlives what it was taken of, and the rules may change after: it keeps the names,
//! which the rules of the moment are read against, not only what they said then.

use std::collections::HashSet;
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
    /// The lists of the names.
    pub(crate) fn lists(&self) -> impl Iterator<Item = &SharedNames> {
        std::iter::once(&self.made).chain(&self.former)
    }
}

/// All the names that count for something made of many parts: the list each part goes by, held
/// once however many parts share it, and read when a rule asks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AllNames(Vec<SharedNames>);

impl AllNames {
    /// The lists it holds.
    pub(crate) fn lists(&self) -> &[SharedNames] {
        &self.0
    }

    /// Each name the lists share, once.
    pub(crate) fn iter(&self) -> impl Iterator<Item = &Arc<Names>> {
        let mut read = HashSet::new();
        (self.0.iter())
            .flat_map(|list| list.iter())
            .filter(move |names| read.insert(Arc::as_ptr(names)))
    }
}

impl From<Vec<Arc<Names>>> for AllNames {
    fn from(names: Vec<Arc<Names>>) -> Self {
        [&SharedNames::from(names)].into_iter().collect()
    }
}

impl<'a> Extend<&'a SharedNames> for AllNames {
    fn extend<L: IntoIterator<Item = &'a SharedNames>>(&mut self, lists: L) {
        for list in lists {
            // Neighbours often share theirs.
            let held = self.0.iter().rev().any(|held| Arc::ptr_eq(held, list));
            if !held && !list.is_empty() {
                self.0.push(Arc::clone(list));
            }
        }
    }
}

impl<'a> FromIterator<&'a SharedNames> for AllNames {
    fn from_iter<L: IntoIterator<Item = &'a SharedNames>>(lists: L) -> Self {
        let mut all = Self::default();
        all.extend(lists);
        all
    }
}

/// What is shown, by all it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    /// A window: the names that count for its contents.
    Window(AllNames),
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

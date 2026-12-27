// SPDX-License-Identifier: GPL-3.0-or-later
//! What a picture shows, as the rules of `[[capture.hide]]` know it (ADR-045 decision 5). A
//! picture outlives what it was taken of, and the rules may change after: it keeps the names,
//! which the rules of the moment are read against, not only what they said then.

use std::rc::Rc;

use super::HideFrom;

/// What a client calls one of its windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Names {
    pub(crate) app_id: String,
    pub(crate) title: String,
}

/// What is shown, by all it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Subject {
    /// A window: each of the names that count for its contents.
    Window(Vec<Rc<Names>>),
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

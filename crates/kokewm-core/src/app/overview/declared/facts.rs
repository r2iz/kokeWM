// SPDX-License-Identifier: GPL-3.0-or-later
//! What the app derives from a declared mode's scene rather than reading a declaration of it
//! (m7-plan 4.6; CX2-9, J-5383, J-5498).

use std::collections::BTreeSet;

use super::mode::{Source, Template, View};

/// A draw path a scene uses: each has today's trial marker and budget (`app::effects`'s
/// `Effect` of the same name).
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum DrawPath {
    /// Miniatures of groups (today's expo).
    Expo,
    /// Faces of a row of groups (today's cube).
    Cube,
    /// Miniatures of windows (today's switcher).
    Switcher,
}

/// The draw paths of templates over `source`: a GROUP node is a face over a group row (Cube)
/// and a miniature otherwise (Expo), a WINDOW node a window's miniature (Switcher), and the
/// windows in place use none. A mode of several views uses several; it opens only when each
/// path's trial and budget let it.
pub(crate) fn draw_paths(source: Source, templates: &[Template]) -> BTreeSet<DrawPath> {
    templates
        .iter()
        .filter_map(|t| draw_path(t.view, source))
        .collect()
}

/// The draw path of a node of `view` over `source` ([`draw_paths`]' rule, J-6658): none for
/// the windows in place.
pub(crate) fn draw_path(view: View, source: Source) -> Option<DrawPath> {
    match (view, source) {
        (View::Group, Source::GroupRow) => Some(DrawPath::Cube),
        (View::Group, _) => Some(DrawPath::Expo),
        (View::Window, _) => Some(DrawPath::Switcher),
        (View::WindowsInPlace, _) => None,
    }
}

/// Whether a change of its output ends a mode of `templates`: only one that shows nothing but
/// the windows in place goes on (today's fast switcher); a miniature or a face ends it. The
/// lock, the VT, a device loss and the output's going end every mode whatever this says.
pub(crate) fn ends_on_output_change(templates: &[Template]) -> bool {
    !templates.iter().all(|t| t.view == View::WindowsInPlace)
}

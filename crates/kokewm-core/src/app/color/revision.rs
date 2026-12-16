// SPDX-License-Identifier: GPL-3.0-or-later
//! The color revision of a surface, and what is drawn again when it or an output's color
//! moves (m5b-plan 3 の 34 and 4.2's table of invalidations; ADR-029 decision 39, ADR-011
//! decisions 5 and 6).
//!
//! A surface's [`SurfaceColorRevision`] goes on with each new plan of its color (the applied
//! description and buffer format changed, `surfaces`). What was drawn of the surface in the
//! old color is drawn again, whole, whatever its buffer's damage says (a commit can change
//! the color alone, without a buffer):
//!
//! - an element that draws the surface in color takes the revision's own id
//!   ([`SurfaceColorRevision::element_id`]): each output's damage tracker sees an element it
//!   did not draw, so it draws all of it where it is and was (a surface element in the
//!   surface's color, `elements::surface_color`: a YCbCr buffer's, and W1's other colors). A
//!   surface drawn as Smithay's plain element (untagged or of an identity decode) shows its
//!   buffer as it is in every revision, and keeps its own id.
//! - a window's raw layer counts its surfaces' revisions ([`WindowColors`]) in what it shows
//!   (`app::window_layers`): a new one draws the layer again, whole, and so the composite
//!   layers and the window captures that sample it see a new layer.
//!
//! An output's drawing epoch (`OutputColorEpoch`, moved by the HDR driver before the first
//! frame of a new color) changes with its encode plan in one operation of its render state
//! (`OutputRenderState::set_color`), which invalidates the render state (ADR-011 decision 6:
//! the scene's history, so that no capture-only encode answers from the scene of the old
//! color and the capture histories start over, the framebuffer-effect elements' ids, the
//! presenter's buffer ages). A return from direct scanout invalidates as it did (ADR-011
//! decision 5), and a device rebuild drops the layers with the renderer's generation
//! (ADR-021).

use smithay::backend::renderer::element::Id;
use smithay::desktop::{LayerSurface, Window};
use smithay::reexports::wayland_server::Resource;
use smithay::reexports::wayland_server::backend::ObjectId;

use super::surfaces::revision_in;

/// The revision of a surface's color: it moves with each new plan, and names the elements
/// that draw the surface's content in that color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceColorRevision {
    count: u64,
    element: Id,
}

impl SurfaceColorRevision {
    /// The revision of a surface's first plan.
    pub(crate) fn first() -> Self {
        Self {
            count: 1,
            element: Id::new(),
        }
    }

    /// The revision of the plan after this one's.
    pub(crate) fn next(&self) -> Self {
        Self {
            count: self.count.saturating_add(1),
            element: Id::new(),
        }
    }

    /// The revision as a number: 1 for a surface's first plan.
    pub(crate) fn get(&self) -> u64 {
        self.count
    }

    /// The id of the elements that draw the surface's content in this revision's color:
    /// another one than any other revision's, of this surface or another, and than the
    /// surface's own (its plain element's).
    pub(crate) fn element_id(&self) -> &Id {
        &self.element
    }
}

/// The color revisions of a window's surfaces (its surface tree's and its popups'; or a
/// layer-shell surface's), those that have a plan: what its raw layer shows changes with
/// them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WindowColors(Vec<(ObjectId, u64)>);

impl WindowColors {
    /// The colors of `window`'s surfaces now.
    pub(crate) fn of(window: &Window) -> Self {
        let mut colors = Vec::new();
        window.with_surfaces(|surface, states| {
            if let Some(revision) = revision_in(states) {
                colors.push((surface.id(), revision));
            }
        });
        Self(colors)
    }

    /// The revisions alone, in the surfaces' order.
    #[cfg(test)]
    pub(crate) fn revisions(&self) -> Vec<u64> {
        self.0.iter().map(|&(_, revision)| revision).collect()
    }

    /// The colors of the layer-shell surface `layer`'s surfaces now (its tree's and its
    /// popups').
    pub(crate) fn of_layer_surface(layer: &LayerSurface) -> Self {
        let mut colors = Vec::new();
        layer.with_surfaces(|surface, states| {
            if let Some(revision) = revision_in(states) {
                colors.push((surface.id(), revision));
            }
        });
        Self(colors)
    }
}

#[cfg(test)]
mod tests {
    use super::SurfaceColorRevision;

    #[test]
    fn each_revision_counts_on_and_has_an_element_id_of_its_own() {
        let first = SurfaceColorRevision::first();
        let second = first.next();
        let third = second.next();

        assert_eq!(
            [first.get(), second.get(), third.get()],
            [1, 2, 3],
            "counted from 1"
        );
        assert_ne!(first.element_id(), second.element_id());
        assert_ne!(second.element_id(), third.element_id());
        assert_ne!(first.element_id(), third.element_id());
        assert_eq!(first.clone().element_id(), first.element_id(), "kept");
        assert_ne!(
            SurfaceColorRevision::first().element_id(),
            first.element_id(),
            "another surface's first revision"
        );
    }
}

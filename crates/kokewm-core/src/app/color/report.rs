// SPDX-License-Identifier: GPL-3.0-or-later
//! The color of the mapped toplevels' surfaces as kokeWM applies it now (`kokectl debug
//! surfaces`; m5b-plan 7.1 s10-mpv, 7.2 s10-yuv): for each toplevel in the order it mapped,
//! its own surface and then its subsurfaces in the order Smithay walks its tree, each with the
//! color its latest commit left it ([`SurfaceColorReport`]). Popups are not toplevels' content
//! here; titles are never read.

use smithay::wayland::compositor::{TraversalAction, with_surface_tree_downward};

pub(crate) use super::surfaces::SurfaceColorReport;
use super::surfaces::report_in;
use crate::app::State;
use crate::wm::export::ExportId;

/// A surface's place in its toplevel's tree.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceRole {
    /// The toplevel's own surface.
    Toplevel,
    /// One of its subsurfaces.
    Subsurface,
}

/// One surface of a mapped toplevel, with its color.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ToplevelSurfaceColor {
    /// Its toplevel in the toplevel list.
    pub(crate) toplevel: ExportId,
    /// Its toplevel's app_id.
    pub(crate) app_id: String,
    pub(crate) role: SurfaceRole,
    pub(crate) color: SurfaceColorReport,
}

impl State {
    /// The color of each mapped toplevel's surfaces now, in the order the toplevels mapped.
    pub(crate) fn toplevel_surface_colors(&mut self) -> Vec<ToplevelSurfaceColor> {
        self.refresh_published();
        let mut colors = Vec::new();
        for toplevel in self.toplevel_list().list() {
            let Some(surface) = self
                .toplevel_list()
                .window(toplevel.id)
                .and_then(|id| self.windows.get(id))
                .and_then(|record| record.window().toplevel().cloned())
                .map(|toplevel| toplevel.wl_surface().clone())
            else {
                continue;
            };
            let mut tree = Vec::new();
            with_surface_tree_downward(
                &surface,
                (),
                |_, _, ()| TraversalAction::DoChildren(()),
                |each, states, ()| {
                    tree.push(ToplevelSurfaceColor {
                        toplevel: toplevel.id,
                        app_id: toplevel.app_id.clone(),
                        role: if *each == surface {
                            SurfaceRole::Toplevel
                        } else {
                            SurfaceRole::Subsurface
                        },
                        color: report_in(states),
                    });
                },
                |_, _, ()| true,
            );
            // Its own surface first; a stable sort keeps the subsurfaces in the tree's order.
            tree.sort_by_key(|s| s.role != SurfaceRole::Toplevel);
            colors.extend(tree);
        }
        colors
    }
}

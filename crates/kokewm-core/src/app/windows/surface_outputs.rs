// SPDX-License-Identifier: GPL-3.0-or-later
//! Whether each surface of a window is on an output: the surfaces of the toplevel's
//! subsurface tree and of each popup's, by the overlap of each mapped surface with the
//! output's rectangle.
//!
//! Smithay's `Window::output_enter` does this too, but puts a popup's surfaces at the
//! popup's position alone: off by the difference between the window's window geometry
//! offset and the popup's (client-side shadows), so a popup near an output's edge was on
//! the wrong outputs.

use smithay::backend::renderer::utils::RendererSurfaceStateUserData;
use smithay::desktop::{PopupManager, Window};
use smithay::output::Output;
use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::compositor::{SurfaceData, TraversalAction, with_surface_tree_downward};

/// Tells each surface of `window` whether it is on `output`, whose logical rectangle is
/// `rect` in the coordinates of the window's surface tree (the toplevel surface's (0, 0)
/// at the origin).
pub(super) fn show_on(window: &Window, output: &Output, rect: Rectangle<i32, Logical>) {
    let Some(toplevel) = window.toplevel() else {
        return;
    };
    let root = toplevel.wl_surface();
    show_tree_on(root, output, rect);
    let geometry = window.geometry().loc;
    for (popup, at) in PopupManager::popups_for_surface(root) {
        // Where the popup's surface tree starts: its window geometry is at `at` from the
        // window's.
        let origin = geometry + at - popup.geometry().loc;
        show_tree_on(
            popup.wl_surface(),
            output,
            Rectangle::new(rect.loc - origin, rect.size),
        );
    }
}

/// Tells each surface of the subsurface tree of `root` whether it is on `output`, whose
/// rectangle is `rect` in the tree's coordinates: a mapped surface (with mapped parents)
/// that overlaps it is.
fn show_tree_on(root: &WlSurface, output: &Output, rect: Rectangle<i32, Logical>) {
    with_surface_tree_downward(
        root,
        Some(Point::<i32, Logical>::from((0, 0))),
        |_, states, parent| match (parent, shown_at(states)) {
            (Some(parent), Some(shown)) => TraversalAction::DoChildren(Some(*parent + shown.loc)),
            _ => TraversalAction::DoChildren(None),
        },
        |surface, states, parent| {
            let on = parent.is_some_and(|parent| {
                shown_at(states).is_some_and(|shown| {
                    rect.overlaps(Rectangle::new(parent + shown.loc, shown.size))
                })
            });
            if on {
                output.enter(surface);
            } else {
                output.leave(surface);
            }
        },
        |_, _, _| true,
    );
}

/// Where a mapped surface is, from its parent's (0, 0), and its size; None if unmapped.
fn shown_at(states: &SurfaceData) -> Option<Rectangle<i32, Logical>> {
    let view = states
        .data_map
        .get::<RendererSurfaceStateUserData>()?
        .lock()
        .ok()?
        .view()?;
    Some(Rectangle::new(view.offset, view.dst))
}

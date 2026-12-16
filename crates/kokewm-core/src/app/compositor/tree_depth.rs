// SPDX-License-Identifier: GPL-3.0-or-later
//! The depth of a subsurface tree, which kokeWM bounds (W5C-1): Smithay walks a tree by
//! recursion (a surface's parents in `is_ancestor` and `is_effectively_sync`, its children in
//! a synchronized commit and in `with_surface_tree_*`), so a tree deep enough would use up
//! the stack and end kokeWM. Each new wl_subsurface is checked as it joins its parent, so no
//! tree of a client that is served is deeper than [`MAX_DEPTH`].

use std::fmt;

use smithay::reexports::wayland_server::protocol::wl_surface::WlSurface;
use smithay::wayland::compositor::{get_children, get_parent};

/// How many subsurfaces deep below its root surface a tree may be; also how many popups a
/// chain of popups on popups may have (`app::popups`, J-11347).
pub(in crate::app) const MAX_DEPTH: usize = 64;

/// A subsurface tree deeper than [`MAX_DEPTH`]; its `Display` is what the client is told.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct TooDeep {
    /// How many subsurfaces deep the tree became.
    pub(super) depth: usize,
}

impl fmt::Display for TooDeep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "a subsurface tree too deep: {} levels (limit {MAX_DEPTH})",
            self.depth
        )
    }
}

/// Checks the tree that `subsurface` joined as a child of `parent`: its deepest surface is
/// `parent`'s depth below its root plus the levels of `subsurface`'s own tree. Neither walk
/// recurses.
pub(super) fn check_joined(subsurface: &WlSurface, parent: &WlSurface) -> Result<(), TooDeep> {
    let depth = depth_below_root(parent) + levels(subsurface);
    if depth > MAX_DEPTH {
        Err(TooDeep { depth })
    } else {
        Ok(())
    }
}

/// How many parents `surface` has up to its root.
fn depth_below_root(surface: &WlSurface) -> usize {
    let mut depth = 0;
    let mut at = surface.clone();
    while let Some(parent) = get_parent(&at) {
        depth += 1;
        at = parent;
    }
    depth
}

/// How many levels `surface`'s tree has, `surface` the first.
fn levels(surface: &WlSurface) -> usize {
    let mut deepest = 0;
    let mut to_walk = vec![(surface.clone(), 1)];
    while let Some((at, level)) = to_walk.pop() {
        deepest = deepest.max(level);
        to_walk.extend(
            get_children(&at)
                .into_iter()
                .map(|child| (child, level + 1)),
        );
    }
    deepest
}

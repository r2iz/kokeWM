// SPDX-License-Identifier: GPL-3.0-or-later
//! Where taskbars show the toplevels, as the squeezimize's targets (m6-plan 4.4's
//! `set_rectangle` row, 12 の 6; ADR-030 decision 11; Codex's PR-04): a hint nobody answers.
//! Each row is one handle's rectangle of one window, kept as the taskbar gave it (a surface
//! and a rectangle in its surface-local coordinates), and resolved on the desktop only when
//! a minimize starts, so that a bar that moved or an output laid out again since is where
//! the window squeezes into.
//!
//! - A rectangle of width = height = 0 removes the handle's row; a handle that is closed or
//!   destroyed loses its rows.
//! - The row a window's minimize squeezes into is that of the handle that asked for the
//!   minimize last, if it has one; else the one set last. It resolves to the surface's
//!   corner on the desktop plus the rectangle's, while the surface lives and shows (a placed
//!   layer surface, or a shown window's); its far corner must not overflow `i32`. A row
//!   that does not resolve leaves the squeezimize its default target.

use std::collections::BTreeMap;

use koke_geom::{GlobalLogical, Point, Rect, Size};

use crate::protocols::foreign_toplevel::SurfaceRect;

/// One handle's rectangle of one window, and when it was set.
#[derive(Clone, Debug)]
struct Row<H, S> {
    handle: H,
    surface: S,
    rect: SurfaceRect,
    set: u64,
}

/// The rectangles of windows `W` given by handles `H` on surfaces `S` (a weak reference:
/// the table does not keep a surface alive).
#[derive(Debug)]
pub(crate) struct Rectangles<W, H, S> {
    rows: BTreeMap<W, Vec<Row<H, S>>>,
    /// The handle that asked for each window's minimize (or its restore) last.
    minimizer: BTreeMap<W, H>,
    /// The sets so far, which order the rows.
    sets: u64,
}

impl<W, H, S> Default for Rectangles<W, H, S> {
    fn default() -> Self {
        Self {
            rows: BTreeMap::new(),
            minimizer: BTreeMap::new(),
            sets: 0,
        }
    }
}

impl<W: Ord + Copy, H: Eq + Copy, S> Rectangles<W, H, S> {
    /// Handle `handle` shows `window` in `rect` of `surface`; `None` removes its row.
    pub(crate) fn set(&mut self, window: W, handle: H, hint: Option<(S, SurfaceRect)>) {
        let rows = self.rows.entry(window).or_default();
        rows.retain(|row| row.handle != handle);
        if let Some((surface, rect)) = hint {
            self.sets += 1;
            rows.push(Row {
                handle,
                surface,
                rect,
                set: self.sets,
            });
        }
        if rows.is_empty() {
            self.rows.remove(&window);
        }
    }

    /// Handle `handle` asked for `window`'s minimize or its restore.
    pub(crate) fn minimizing(&mut self, window: W, handle: H) {
        self.minimizer.insert(window, handle);
    }

    /// `window`'s minimize or restore started: who asked for it is forgotten.
    pub(crate) fn minimize_started(&mut self, window: W) {
        self.minimizer.remove(&window);
    }

    /// Handle `handle` is closed or destroyed: its rows go.
    pub(crate) fn forget_handle(&mut self, handle: H) {
        self.rows.retain(|_, rows| {
            rows.retain(|row| row.handle != handle);
            !rows.is_empty()
        });
        self.minimizer.retain(|_, minimizer| *minimizer != handle);
    }

    /// Where `window` squeezes into on the desktop as its minimize starts (see the module
    /// documentation), where `corner` says where a surface's (0, 0) is while it lives and
    /// shows; `None`: the squeezimize's default.
    pub(crate) fn target(
        &self,
        window: W,
        corner: impl Fn(&S) -> Option<Point<f64, GlobalLogical>>,
    ) -> Option<Rect<f64, GlobalLogical>> {
        let rows = self.rows.get(&window)?;
        let by_minimizer = self
            .minimizer
            .get(&window)
            .and_then(|&minimizer| rows.iter().find(|row| row.handle == minimizer));
        let row = by_minimizer.or_else(|| rows.iter().max_by_key(|row| row.set))?;
        let SurfaceRect {
            x,
            y,
            width,
            height,
        } = row.rect;
        x.checked_add(width)?;
        y.checked_add(height)?;
        let origin = corner(&row.surface)?;
        let at = Point::new(origin.x() + f64::from(x), origin.y() + f64::from(y));
        Rect::new(at, Size::new(f64::from(width), f64::from(height)).ok()?).ok()
    }

    /// Whether no row is kept.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.rows.is_empty() && self.minimizer.is_empty()
    }
}

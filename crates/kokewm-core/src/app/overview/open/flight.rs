// SPDX-License-Identifier: GPL-3.0-or-later
//! Where an open mode draws a window's thumbnail while the pointer carries it and while it
//! flies from where it was let go to its tile (m8-plan 3.3; J-8441): pure, one homography a
//! frame, O(1) a flight.
//!
//! | Part | Rule |
//! |---|---|
//! | the lift | its tile's map, then moved by the pointer's way ([`lifted`]): the point the press held stays under the pointer |
//! | a flight | from the corners where it was let go (or drawn, for a send by a key) to the corners its tile draws it at, each corner `(1 - p)·from + p·to`, the map the homography onto them ([`onto`]): a translation when the two are a translation apart (the default expo's tiles), continuous between tiles of other sizes or perspectives; the tile's corners are read at each frame |
//! | p | 0 to 1 by the SDK's default spring ([`SpringSpec::SMOOTH`], SwiftUI-like), its start velocity the release's along the way: the pointer's velocity on the line between the corners' centres over that line's length², within ±[`MAX_START_RATE`] a second |
//! | at once | a corner that is not finite, corners already at the tile's (each within [`AT_ITS_TILE`]: a drop that keeps the window where it was let go, the default expo's), or a frame's corners no homography draws the window onto (no area, its back, a corner on the line at infinity): the flight lands (its window shows in its tile) |
//! | how many | at most [`MAX_FLIGHTS`]: one more lands the oldest at once; a window flies once (its new flight replaces the old) |

use std::collections::VecDeque;

use koke_geom::{Homography, OutputPhysical, Point, Rect};
use koke_time::MonoTime;
use koke_ui::animate::{Precision, Transition};
use koke_ui::{Animation, SpringSpec};

use crate::wm::WindowId;

/// A window's drawn corners on its output: top left, top right, bottom right, bottom left.
pub(crate) type Corners = [Point<f64, OutputPhysical>; 4];

/// How many windows fly at once (m8-plan 3.3).
pub(crate) const MAX_FLIGHTS: usize = 4;

/// How near its tile's corners, in output physical px, a window let go is already there.
pub(crate) const AT_ITS_TILE: f64 = 0.5;

/// The fastest start of p, a second: a flick over a short way flies past its tile by a few
/// hundredths of the way at most (`SpringSpec::SMOOTH`), not by many times it.
pub(crate) const MAX_START_RATE: f64 = 20.0;

/// The map of a lifted window: its tile's `tile`, then moved by `by` (output physical px).
pub(crate) fn lifted(
    tile: &Homography<OutputPhysical, OutputPhysical>,
    by: (f64, f64),
) -> Homography<OutputPhysical, OutputPhysical> {
    tile.then(&Homography::from_rows([
        [1.0, 0.0, by.0],
        [0.0, 1.0, by.1],
        [0.0, 0.0, 1.0],
    ]))
}

/// The homography that takes `rect`'s corners onto `quad`'s: `None` when there is none that
/// draws `rect` with an area, its front up and every point in front of the line at infinity
/// (a quad that is not convex, or not finite).
pub(crate) fn onto(
    rect: Rect<f64, OutputPhysical>,
    quad: Corners,
) -> Option<Homography<OutputPhysical, OutputPhysical>> {
    if !finite(&quad) || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let [(x0, y0), (x1, y1), (x2, y2), (x3, y3)] = quad.map(|p| (p.x(), p.y()));
    // The unit square onto the quad (Heckbert's square-to-quad): its third row is (g, h, 1).
    let (sx, sy) = (x0 - x1 + x2 - x3, y0 - y1 + y2 - y3);
    let (dx1, dx2, dy1, dy2) = (x1 - x2, x3 - x2, y1 - y2, y3 - y2);
    let den = dx1 * dy2 - dx2 * dy1;
    if den == 0.0 {
        return None;
    }
    let g = (sx * dy2 - dx2 * sy) / den;
    let h = (dx1 * sy - sx * dy1) / den;
    let square = Homography::<OutputPhysical, OutputPhysical>::from_rows([
        [x1 - x0 + g * x1, x3 - x0 + h * x3, x0],
        [y1 - y0 + g * y1, y3 - y0 + h * y3, y0],
        [g, h, 1.0],
    ]);
    let unit = Homography::from_rows([
        [1.0 / rect.width(), 0.0, -rect.left() / rect.width()],
        [0.0, 1.0 / rect.height(), -rect.top() / rect.height()],
        [0.0, 0.0, 1.0],
    ]);
    let map = unit.then(&square);
    map.project(rect)
        .ok()
        .filter(|drawn| drawn.faces_front())
        .map(|_| map)
}

fn finite(corners: &Corners) -> bool {
    corners
        .iter()
        .all(|p| p.x().is_finite() && p.y().is_finite())
}

fn centre(corners: &Corners) -> (f64, f64) {
    let (x, y) = corners
        .iter()
        .fold((0.0, 0.0), |(x, y), p| (x + p.x(), y + p.y()));
    (x / 4.0, y / 4.0)
}

/// p's start velocity from `from` to `to` at the pointer's `velocity` (the module's table).
fn start_rate(from: &Corners, to: &Corners, velocity: [f64; 2]) -> f64 {
    let ((ax, ay), (bx, by)) = (centre(from), centre(to));
    let (dx, dy) = (bx - ax, by - ay);
    let length2 = dx * dx + dy * dy;
    if length2 < 1.0 {
        return 0.0;
    }
    let rate = (velocity[0] * dx + velocity[1] * dy) / length2;
    if rate.is_finite() {
        rate.clamp(-MAX_START_RATE, MAX_START_RATE)
    } else {
        0.0
    }
}

/// One window's flight to its tile (the module's table).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Flight {
    window: WindowId,
    /// The GROUP template whose tile it flies to.
    template: usize,
    from: Corners,
    /// p: 0 where it was let go, 1 at its tile.
    progress: Transition<f64>,
}

impl Flight {
    /// `window`'s flight to its tile of `template` from `from` toward `to` (where that tile
    /// draws it now), at the pointer's `velocity` (output physical px a second) from `start`;
    /// none when a corner is not finite or `from` is at `to` already (it lands at once).
    pub(crate) fn new(
        window: WindowId,
        template: usize,
        from: Corners,
        to: Corners,
        velocity: [f64; 2],
        start: MonoTime,
    ) -> Option<Self> {
        if !finite(&from) || !finite(&to) {
            return None;
        }
        let there =
            (from.iter().zip(&to)).all(|(a, b)| (a.x() - b.x()).hypot(a.y() - b.y()) < AT_ITS_TILE);
        if there {
            return None;
        }
        let progress = Transition::new(
            &Animation::Spring(SpringSpec::SMOOTH),
            0.0,
            start_rate(&from, &to, velocity),
            1.0,
            start,
            Precision::Fraction,
        );
        Some(Self {
            window,
            template,
            from,
            progress,
        })
    }

    pub(crate) fn window(&self) -> WindowId {
        self.window
    }

    pub(crate) fn template(&self) -> usize {
        self.template
    }

    /// Its corners at `t` on the way to `to` (where its tile draws it at `t`).
    pub(crate) fn corners_at(&self, to: &Corners, t: MonoTime) -> Corners {
        let p = self.progress.sample(t);
        let mut corners = self.from;
        for (c, b) in corners.iter_mut().zip(to) {
            // At p = 1 exactly its tile's corners (no rounding of `from` left in them).
            *c = Point::new(c.x() * (1.0 - p) + b.x() * p, c.y() * (1.0 - p) + b.y() * p);
        }
        corners
    }

    /// The map of its window (`rect`, before the map) at `t` on the way to `to`; none when
    /// none draws it there (it lands at once).
    pub(crate) fn map_at(
        &self,
        rect: Rect<f64, OutputPhysical>,
        to: &Corners,
        t: MonoTime,
    ) -> Option<Homography<OutputPhysical, OutputPhysical>> {
        onto(rect, self.corners_at(to, t))
    }

    /// Whether it is at its tile at `t`.
    pub(crate) fn landed(&self, t: MonoTime) -> bool {
        self.progress.is_done(t)
    }

    /// p's velocity at `t`, a second.
    #[cfg(test)]
    pub(crate) fn rate(&self, t: MonoTime) -> f64 {
        self.progress.velocity(t)
    }
}

/// The flights of an open mode, at most [`MAX_FLIGHTS`] (the module's table).
#[derive(Clone, Debug, Default)]
pub(crate) struct Flights {
    /// Oldest first.
    flying: VecDeque<Flight>,
}

impl Flights {
    /// `flight` takes off: its window's flight before it lands, then past [`MAX_FLIGHTS`] the
    /// oldest; the window that landed for the room, if one did.
    pub(crate) fn start(&mut self, flight: Flight) -> Option<WindowId> {
        self.land(flight.window);
        let oldest = (self.flying.len() >= MAX_FLIGHTS)
            .then(|| self.flying.pop_front())
            .flatten()
            .map(|f| f.window);
        self.flying.push_back(flight);
        oldest
    }

    /// `window`'s flight lands at once; whether it flew.
    pub(crate) fn land(&mut self, window: WindowId) -> bool {
        let before = self.flying.len();
        self.flying.retain(|f| f.window != window);
        self.flying.len() != before
    }

    /// The flights at their tiles by `t` land.
    pub(crate) fn landed_by(&mut self, t: MonoTime) {
        self.flying.retain(|f| !f.landed(t));
    }

    /// Every flight lands at once.
    pub(crate) fn clear(&mut self) {
        self.flying.clear();
    }

    /// Whether one is on its way at `t`.
    pub(crate) fn moving(&self, t: MonoTime) -> bool {
        self.flying.iter().any(|f| !f.landed(t))
    }

    /// The flights, the newest first.
    pub(crate) fn newest_first(&self) -> impl Iterator<Item = &Flight> {
        self.flying.iter().rev()
    }

    /// `window`'s flight, if it flies.
    pub(crate) fn of(&self, window: WindowId) -> Option<&Flight> {
        self.flying.iter().find(|f| f.window == window)
    }
}

#[cfg(test)]
mod tests;

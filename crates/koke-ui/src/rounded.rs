// SPDX-License-Identifier: GPL-3.0-or-later

use crate::layout::{UiPoint, UiRect};

/// Whether `point` is within the rounded `frame` and its half-open bounds.
/// The radii are in logical px, clockwise from the top-left, each capped at half the shorter side.
pub fn client_contains(frame: UiRect, radii: [f32; 4], point: UiPoint) -> bool {
    frame.contains_point(point)
        && inside_corners(frame, fit_radii(frame, radii.map(f64::from)), point)
}

pub(crate) fn uniform_radius(frame: UiRect, radius: f64) -> f64 {
    fit_radius(positive_radius(radius), max_radius(frame))
}

pub(crate) fn client_radii(
    frame: UiRect,
    radius: f64,
    ancestors: impl IntoIterator<Item = (UiRect, f64)>,
) -> [f32; 4] {
    if frame.is_empty() {
        return [0.0; 4];
    }
    let mut radii = [positive_radius(radius); 4];
    for (ancestor, radius) in ancestors {
        let radius = uniform_radius(ancestor, radius);
        if radius == 0.0 {
            continue;
        }
        let left = frame.left() - ancestor.left();
        let right = ancestor.right() - frame.right();
        let top = frame.top() - ancestor.top();
        let bottom = ancestor.bottom() - frame.bottom();
        for (corner, (x, y)) in
            radii
                .iter_mut()
                .zip([(left, top), (right, top), (right, bottom), (left, bottom)])
        {
            if x >= 0.0 && y >= 0.0 {
                *corner = corner.max(radius - x.max(y));
            }
        }
    }

    fit_radii(frame, radii).map(|radius| radius.min(f64::from(f32::MAX)) as f32)
}

pub(crate) fn inside_corners(frame: UiRect, radii: [f64; 4], point: UiPoint) -> bool {
    let (x, y) = (point.x(), point.y());
    let (left, right) = (x - frame.left(), frame.right() - x);
    let (top, bottom) = (y - frame.top(), frame.bottom() - y);
    radii
        .into_iter()
        .zip([(left, top), (right, top), (right, bottom), (left, bottom)])
        .all(|(radius, (dx, dy))| {
            dx >= radius || dy >= radius || (dx - radius).hypot(dy - radius) <= radius
        })
}

pub(crate) fn fit_radii(frame: UiRect, radii: [f64; 4]) -> [f64; 4] {
    let max = max_radius(frame);
    radii.map(|radius| fit_radius(radius, max))
}

fn max_radius(frame: UiRect) -> f64 {
    (frame.width().min(frame.height()) / 2.0).max(0.0)
}

fn fit_radius(radius: f64, max: f64) -> f64 {
    if radius.is_nan() {
        0.0
    } else {
        radius.clamp(0.0, max)
    }
}

fn positive_radius(radius: f64) -> f64 {
    if radius.is_finite() && radius > 0.0 {
        radius
    } else {
        0.0
    }
}

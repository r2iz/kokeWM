// SPDX-License-Identifier: GPL-3.0-or-later
//! An agent's pointer: a notched arrowhead with no tail, so that its form alone tells it
//! from the user's, and the agent's number as the panel says it.

#[cfg(test)]
mod tests;

use koke_geom::OutputFrame;

use super::paint::{Paint, accent, opaque};
use super::template::{CursorInk, PANEL};
use super::{Area, Location};
use crate::elements::effect::SdfShape;
use crate::elements::scanout::ScanoutShapeElement;

/// The pointer of agent `peer` with its hotspot at `at` and a ring of opacity `ring`; `None`
/// on an output that does not contain it. Near the right and bottom edges it turns inward
/// around the hotspot.
pub(super) fn paint(
    frame: OutputFrame,
    at: Location,
    peer: u64,
    desktop: bool,
    ring: u8,
) -> Option<ScanoutShapeElement> {
    ScanoutShapeElement::group(shapes(frame, at, peer, desktop, ring)?)
}

fn shapes(
    frame: OutputFrame,
    at: Location,
    peer: u64,
    desktop: bool,
    ring: u8,
) -> Option<Vec<SdfShape>> {
    let output = frame.logical_rect().to_f64();
    if !output.contains_point(at) {
        return None;
    }
    let cursor = &PANEL.cursor;
    let accent = accent(desktop);
    let color = |ink| match ink {
        CursorInk::Fixed(rgb) => opaque(rgb),
        CursorInk::Accent => accent,
    };
    let mut paint = Paint::new(frame);
    if ring > 0 {
        let opacity = f32::from(ring) / f32::from(u8::MAX);
        for band in cursor.ring.bands {
            let area = Area::from_edges(
                at.x() - band.radius,
                at.y() - band.radius,
                at.x() + band.radius,
                at.y() + band.radius,
            );
            let color = color(band.ink) * opacity;
            paint.border(area.ok()?, band.radius, band.width, color)?;
        }
    }

    let badge = &cursor.badge;
    let label = peer.to_string();
    let text = Paint::dots_size(&label, badge.dot);
    let size = [0, 1].map(|i| text[i] + 2. * badge.padding[i]);
    // How far it goes from the hotspot on each axis.
    let reach = [0, 1].map(|i| {
        (cursor.strokes.iter())
            .map(|s| s.from[i].max(s.to[i]) + s.width / 2.)
            .fold(badge.at[i] + size[i], f64::max)
    });
    let side = |before: f64, after: f64, reach: f64| {
        if after < reach && before > after {
            -1.
        } else {
            1.
        }
    };
    let (sx, sy) = (
        side(at.x() - output.left(), output.right() - at.x(), reach[0]),
        side(at.y() - output.top(), output.bottom() - at.y(), reach[1]),
    );
    let place = |[x, y]: [f64; 2]| Location::new(at.x() + sx * x, at.y() + sy * y);

    for stroke in cursor.strokes {
        let (from, to) = (place(stroke.from), place(stroke.to));
        paint.line(from, to, stroke.width, color(stroke.ink));
    }

    let near = place(badge.at);
    let far = place([0, 1].map(|i| badge.at[i] + size[i]));
    let (left, top) = (near.x().min(far.x()), near.y().min(far.y()));
    let rect = Area::from_edges(left, top, left + size[0], top + size[1]).ok()?;
    paint.fill(rect, badge.radius, color(badge.fill))?;
    paint.border(rect, badge.radius, badge.border, color(badge.edge))?;
    let text_at = Location::new(left + badge.padding[0], top + badge.padding[1]);
    paint.dots(text_at, badge.dot, &label, color(badge.ink))?;
    Some(paint.shapes)
}
